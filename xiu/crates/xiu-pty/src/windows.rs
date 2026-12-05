//! ConPTY (design §4.1), in its order:
//!
//! 1. the program's full path ([`crate::resolve`], with [`SystemProbe`]);
//! 2. two synchronous pipes (`CreatePipe`), the console's input and output;
//! 3. `CreatePseudoConsole` with the size clamped and no flags for a tab (only the C1 spike passes others, never
//!    `WIN32_INPUT_MODE` or passthrough);
//! 4. Xiu's copies of the console's own ends closed; the input's write end kept open for the whole session;
//! 5. an attribute list with `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`;
//! 6. `STARTUPINFOEXW` with `STARTF_USESTDHANDLES` and no standard handles, so none of Xiu's own reaches the shell;
//! 7. `CreateProcessW` with no handles inherited, suspended, with the environment block (§4.3), and never
//!    `CREATE_NO_WINDOW`, `DETACHED_PROCESS` or `CREATE_NEW_CONSOLE`;
//! 8. a job object per tab (`BREAKAWAY_OK`, never `KILL_ON_JOB_CLOSE`), the child put in it while suspended, then
//!    resumed;
//! 9. `ResizePseudoConsole` for sizes, `ClosePseudoConsole` by the session's closer thread.
//!
//! Which ConPTY: Windows' own (inbox conhost), or Microsoft's `conpty.dll` (with its `OpenConsole.exe` beside it)
//! loaded by its full path only, for the C1 spike.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, FALSE, HANDLE, HMODULE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

use crate::running::Proc;
use crate::{Ended, Pty, Size, Spawned};

/// The flags a tab's process is created with (§4.1, step 7): extended start-up information (for the attribute
/// list), a UTF-16 environment block, and suspended until it is in the tab's job.
pub const CREATION_FLAGS: PROCESS_CREATION_FLAGS =
    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;

/// The job's only limit flag (§4.1, step 8): programs that ask to leave the job still can. Never
/// `KILL_ON_JOB_CLOSE`, so Xiu ending never kills a tab's programs.
pub const JOB_LIMITS: u32 = JOB_OBJECT_LIMIT_BREAKAWAY_OK;

/// `CreatePseudoConsole`'s flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags(u32);

impl Flags {
    /// `PSEUDOCONSOLE_INHERIT_CURSOR`: never for a tab (§3.2, rule 7); C1 records the restart with it.
    pub const INHERIT_CURSOR: u32 = 0x1;
    /// `PSEUDOCONSOLE_RESIZE_QUIRK` (undocumented): only if C1 shows it settles §4.5's resize question.
    pub const RESIZE_QUIRK: u32 = 0x2;
    /// `PSEUDOCONSOLE_WIN32_INPUT_MODE`: never in 0.23 (§5.15).
    pub const WIN32_INPUT_MODE: u32 = 0x4;
    /// `PSEUDOCONSOLE_PASSTHROUGH_MODE` of newer OpenConsoles: never.
    pub const PASSTHROUGH: u32 = 0x8;

    /// A tab's: none (§4.1, step 3).
    pub const fn tab() -> Flags {
        Flags(0)
    }

    /// The C1 spike's, to record what each changes: anything but win32-input-mode and passthrough.
    pub fn spike(raw: u32) -> Result<Flags, String> {
        if raw & (Self::WIN32_INPUT_MODE | Self::PASSTHROUGH) != 0 {
            return Err(format!(
                "flags 0x{raw:X}: win32-input-mode and passthrough are never passed"
            ));
        }
        Ok(Flags(raw))
    }

    pub fn raw(self) -> u32 {
        self.0
    }
}

type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
type CloseFn = unsafe extern "system" fn(HPCON);

/// Which ConPTY makes the pseudoconsoles: Windows' own, or Microsoft's `conpty.dll` by its full path.
pub struct Api {
    create: CreateFn,
    resize: ResizeFn,
    close: CloseFn,
    /// What it is, for the recordings: `inbox` or the DLL's path.
    pub name: String,
}

impl Api {
    /// Windows' own (kernel32's, served by the inbox conhost).
    pub fn inbox() -> Arc<Api> {
        Arc::new(Api {
            create: CreatePseudoConsole,
            resize: ResizePseudoConsole,
            close: ClosePseudoConsole,
            name: "inbox".into(),
        })
    }

    /// Microsoft's `conpty.dll`, loaded by its full path only (§4.1: never from PATH or the current folder); it
    /// starts the `OpenConsole.exe` beside it. Kept loaded for the process's life.
    pub fn dll(path: &Path) -> io::Result<Arc<Api>> {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "conpty.dll needs its full path",
            ));
        }
        let wide = wide(path.as_os_str());
        // SAFETY: a NUL-ended UTF-16 path; the flags keep the search to the DLL's own folder and System32.
        let module: HMODULE = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        let find = |name: &[u8]| -> io::Result<unsafe extern "system" fn() -> isize> {
            // SAFETY: `name` is NUL-ended ASCII; `module` stays loaded (never freed).
            unsafe { GetProcAddress(module, name.as_ptr()) }.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "{} has no {}",
                        path.display(),
                        String::from_utf8_lossy(&name[..name.len() - 1])
                    ),
                )
            })
        };
        let (create, resize, close) = (
            find(b"CreatePseudoConsole\0")?,
            find(b"ResizePseudoConsole\0")?,
            find(b"ClosePseudoConsole\0")?,
        );
        // SAFETY: the DLL exports these names with kernel32's signatures (its conpty.h); the pointers are only
        // cast to those types.
        Ok(Arc::new(unsafe {
            Api {
                create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFn>(
                    create,
                ),
                resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, ResizeFn>(
                    resize,
                ),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseFn>(close),
                name: path.display().to_string(),
            }
        }))
    }
}

/// What to start in a new pseudoconsole.
pub struct Start {
    /// The program's full path (resolved, §4.1 step 1).
    pub program: String,
    pub args: Vec<String>,
    /// The start folder; Xiu's own when `None`.
    pub cwd: Option<PathBuf>,
    /// The environment block ([`crate::env::windows_block`]).
    pub env: Vec<u16>,
    pub size: Size,
    pub flags: Flags,
}

/// A handle closed when dropped.
struct Owned(HANDLE);

// SAFETY: a kernel handle may be used and closed from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Owned {
    fn take(&mut self) -> HANDLE {
        std::mem::replace(&mut self.0, std::ptr::null_mut())
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: the handle is ours and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// A child in a pseudoconsole: the pseudoconsole, the process and its job.
pub struct Conpty {
    api: Arc<Api>,
    hpc: HPCON,
    process: Owned,
    job: Option<Owned>,
    pid: u32,
    closed: AtomicBool,
}

// SAFETY: the pseudoconsole's handle is used by one thread at a time by the session's rules (the writer resizes, the
// closer closes, once); ConPTY's calls may come from any thread.
unsafe impl Send for Conpty {}
unsafe impl Sync for Conpty {}

/// Starts `start` in a new pseudoconsole made by `api`.
pub fn spawn(api: &Arc<Api>, start: &Start) -> io::Result<Spawned> {
    let size = start.size.clamped();
    let (in_read, in_write) = pipe()?;
    let (out_read, out_write) = pipe()?;
    let mut hpc: HPCON = 0;
    let coord = COORD {
        X: size.cols as i16,
        Y: size.rows as i16,
    };
    // SAFETY: the pipes' handles are valid; `hpc` receives the pseudoconsole.
    let hr = unsafe { (api.create)(coord, in_read.0, out_write.0, start.flags.raw(), &mut hpc) };
    if hr < 0 {
        return Err(io::Error::other(format!(
            "CreatePseudoConsole failed: 0x{:08X}",
            hr as u32
        )));
    }
    // the console holds its own ends now (step 4)
    drop(in_read);
    drop(out_write);
    match start_process(hpc, start) {
        Ok((process, pid, job)) => {
            let mut out_read = out_read;
            let mut in_write = in_write;
            // SAFETY: each handle is ours alone, moved into the File that closes it.
            let reader = unsafe { File::from_raw_handle(out_read.take()) };
            let writer = unsafe { File::from_raw_handle(in_write.take()) };
            Ok(Spawned {
                reader: Box::new(reader),
                writer: Box::new(writer),
                pty: Arc::new(Conpty {
                    api: api.clone(),
                    hpc,
                    process,
                    job,
                    pid,
                    closed: AtomicBool::new(false),
                }),
            })
        }
        Err(e) => {
            // nothing started in it, so its close cannot meet a starting child (rule 6)
            // SAFETY: the pseudoconsole was made above and is closed once.
            unsafe { (api.close)(hpc) };
            Err(e)
        }
    }
}

fn start_process(hpc: HPCON, start: &Start) -> io::Result<(Owned, u32, Option<Owned>)> {
    // step 5: the attribute list
    let mut bytes: usize = 0;
    // SAFETY: the first call only asks for the size.
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut bytes) };
    let mut list = vec![0u64; bytes.div_ceil(8)];
    let attrs = list.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
    // SAFETY: `list` holds `bytes` bytes, 8-aligned.
    if unsafe { InitializeProcThreadAttributeList(attrs, 1, 0, &mut bytes) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        // SAFETY: the value is the pseudoconsole's handle itself, as the attribute asks.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                attrs,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                hpc as *const c_void,
                std::mem::size_of::<HPCON>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // step 6: no standard handles
        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.lpAttributeList = attrs;
        // step 7
        let app = wide(start.program.as_ref());
        let mut line = wide(crate::cmdline::command_line(&start.program, &start.args).as_ref());
        let cwd = start.cwd.as_ref().map(|c| wide(c.as_os_str()));
        let mut env = start.env.clone();
        if env.len() < 2 || env[env.len() - 2..] != [0, 0] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the environment block is not ended",
            ));
        }
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer is valid for the call; the command line is writable as CreateProcessW asks.
        let ok = unsafe {
            CreateProcessW(
                app.as_ptr(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                FALSE,
                CREATION_FLAGS,
                env.as_mut_ptr() as *const c_void,
                cwd.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = Owned(pi.hProcess);
        let thread = Owned(pi.hThread);
        // step 8: the job, while suspended
        let job = match tab_job() {
            Ok(job) => {
                // SAFETY: both handles are valid.
                if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
                    log::warn!(
                        "the tab's job could not take its shell: {}",
                        io::Error::last_os_error()
                    );
                    None
                } else {
                    Some(job)
                }
            }
            Err(e) => {
                log::warn!("the tab's job could not be made: {e}");
                None
            }
        };
        // SAFETY: the thread's handle is valid; it was created suspended.
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok((process, pi.dwProcessId, job))
    })();
    // SAFETY: initialized above, deleted once.
    unsafe { DeleteProcThreadAttributeList(attrs) };
    result
}

fn tab_job() -> io::Result<Owned> {
    // SAFETY: an unnamed job with default security.
    let job = Owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
    if job.0.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_LIMITS;
    // SAFETY: `info` is the structure the class names, its size given.
    let ok = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

fn pipe() -> io::Result<(Owned, Owned)> {
    let mut read: HANDLE = std::ptr::null_mut();
    let mut write: HANDLE = std::ptr::null_mut();
    // SAFETY: synchronous, not inheritable (no security attributes), the default size.
    if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((Owned(read), Owned(write)))
}

impl Pty for Conpty {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn resize(&self, size: Size) -> io::Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Ok(());
        }
        let size = size.clamped();
        let coord = COORD {
            X: size.cols as i16,
            Y: size.rows as i16,
        };
        // SAFETY: the pseudoconsole is open (not yet closed, checked above; the writer is stopped before a close).
        let hr = unsafe { (self.api.resize)(self.hpc, coord) };
        if hr < 0 {
            return Err(io::Error::other(format!(
                "ResizePseudoConsole failed: 0x{:08X}",
                hr as u32
            )));
        }
        Ok(())
    }

    fn wait(&self) -> Ended {
        // SAFETY: the process handle stays open for this value's life.
        unsafe { WaitForSingleObject(self.process.0, INFINITE) };
        let mut code = 0u32;
        // SAFETY: as above.
        if unsafe { GetExitCodeProcess(self.process.0, &mut code) } == 0 {
            return Ended::Unknown;
        }
        Ended::from_windows(code)
    }

    fn close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            // SAFETY: closed once.
            unsafe { (self.api.close)(self.hpc) };
        }
    }

    fn running(&self) -> Vec<Proc> {
        let Some(job) = &self.job else {
            return Vec::new();
        };
        job_processes(job.0)
    }

    fn end_forcibly(&self) -> io::Result<()> {
        let Some(job) = &self.job else {
            return Err(io::Error::other("the tab has no job"));
        };
        // SAFETY: the job's handle is valid.
        if unsafe { TerminateJobObject(job.0, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Conpty {
    fn drop(&mut self) {
        if !self.closed.load(Ordering::Acquire) {
            log::warn!("a pseudoconsole was dropped open; closing it now");
            self.close();
        }
    }
}

/// The processes in `job`, by name (never their arguments).
fn job_processes(job: HANDLE) -> Vec<Proc> {
    const MAX: usize = 512;
    let words = 2 + MAX; // two u32 counts (one usize together on 64-bit), then the ids
    let mut buf = vec![0usize; words];
    // SAFETY: the buffer holds the header and MAX ids, its size given.
    let ok = unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * std::mem::size_of::<usize>()) as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let base = buf.as_ptr() as *const u8;
    // SAFETY: the buffer starts with the structure Windows filled; its ids run on past the one the type declares,
    // so they are read through the buffer's own pointer.
    let (n, ids) = unsafe {
        let list = &*(base as *const JOBOBJECT_BASIC_PROCESS_ID_LIST);
        let at = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        (
            (list.NumberOfProcessIdsInList as usize).min(MAX),
            base.add(at) as *const usize,
        )
    };
    (0..n)
        .map(|i| {
            // SAFETY: `n` ids follow the header inside the buffer.
            let pid = unsafe { *ids.add(i) } as u32;
            Proc {
                pid,
                name: process_name(pid).unwrap_or_default(),
            }
        })
        .collect()
}

/// A process's executable's file name, read with the least access there is.
pub fn process_name(pid: u32) -> Option<String> {
    // SAFETY: the handle is checked and closed by Owned.
    let h = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) });
    if h.0.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` units.
    if unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) }
        == 0
    {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Some(path.rsplit('\\').next().unwrap_or(&path).to_string())
}

/// `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)`: no DLL taken from the current folder or from PATH
/// (§4.1, "at its start"). True when it took.
pub fn default_dll_directories() -> bool {
    // SAFETY: a process-wide setting with a fixed flag.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) != 0 }
}

/// Your account's current environment, built fresh (`CreateEnvironmentBlock` with this process's token, nothing
/// inherited), so a tab opened days after Xiu started gets today's PATH (§4.3).
pub fn account_environment() -> io::Result<Vec<(String, String)>> {
    use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
    use windows_sys::Win32::System::Environment::{
        CreateEnvironmentBlock, DestroyEnvironmentBlock,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: this process's own token, for reading.
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
            &mut token,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let token = Owned(token);
    let mut block: *mut c_void = std::ptr::null_mut();
    // SAFETY: Windows allocates the block; it is read up to its double NUL and destroyed below.
    if unsafe { CreateEnvironmentBlock(&mut block, token.0, FALSE) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let units = block as *const u16;
    let mut len = 0usize;
    // SAFETY: the block ends with two NULs.
    unsafe {
        while !(*units.add(len) == 0 && *units.add(len + 1) == 0) {
            len += 1;
        }
    }
    // SAFETY: `len + 2` units are inside the block.
    let slice = unsafe { std::slice::from_raw_parts(units, len + 2) };
    let vars = crate::env::parse_windows_block(slice);
    // SAFETY: made by CreateEnvironmentBlock, destroyed once.
    unsafe { DestroyEnvironmentBlock(block) };
    Ok(vars)
}

/// The system as [`crate::resolve`] asks it: the system folder from `GetSystemDirectoryW`.
pub struct SystemProbe;

impl crate::resolve::Probe for SystemProbe {
    fn system_dir(&self) -> Option<String> {
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        let mut buf = vec![0u16; 512];
        // SAFETY: `buf` holds 512 units.
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
    }
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    fn is_file(&self, path: &str) -> bool {
        Path::new(path).is_file()
    }
    fn own_dir(&self) -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(exe.parent()?.display().to_string())
    }
    fn current_dir(&self) -> Option<String> {
        Some(std::env::current_dir().ok()?.display().to_string())
    }
}

/// A file's version from its version resource (`10.0.26100.7920`), for the recordings: conhost's or
/// OpenConsole's.
pub fn file_version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let name = wide(path.as_os_str());
    let mut ignored = 0u32;
    // SAFETY: a NUL-ended path.
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), &mut ignored) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` holds `size` bytes.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr() as *mut c_void) } == 0
    {
        return None;
    }
    let root = wide("\\".as_ref());
    let mut info: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: the block was filled above; the result points inside it.
    if unsafe {
        VerQueryValueW(
            data.as_ptr() as *const c_void,
            root.as_ptr(),
            &mut info,
            &mut len,
        )
    } == 0
        || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
    {
        return None;
    }
    // SAFETY: a VS_FIXEDFILEINFO inside `data`.
    let f = unsafe { &*(info as *const VS_FIXEDFILEINFO) };
    Some(format!(
        "{}.{}.{}.{}",
        f.dwFileVersionMS >> 16,
        f.dwFileVersionMS & 0xFFFF,
        f.dwFileVersionLS >> 16,
        f.dwFileVersionLS & 0xFFFF
    ))
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, DETACHED_PROCESS,
    };

    #[test]
    fn a_tab_is_created_suspended_with_its_block_and_never_with_a_console_of_its_own() {
        assert_eq!(
            CREATION_FLAGS,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED
        );
        for never in [CREATE_NO_WINDOW, DETACHED_PROCESS, CREATE_NEW_CONSOLE] {
            assert_eq!(CREATION_FLAGS & never, 0);
        }
    }

    #[test]
    fn the_job_lets_programs_leave_and_never_kills_them_when_xiu_ends() {
        assert_eq!(JOB_LIMITS, JOB_OBJECT_LIMIT_BREAKAWAY_OK);
        assert_eq!(JOB_LIMITS & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0);
    }

    #[test]
    fn a_tab_passes_no_flags_and_the_spike_never_win32_input_or_passthrough() {
        assert_eq!(Flags::tab().raw(), 0);
        assert_eq!(
            Flags::spike(Flags::INHERIT_CURSOR | Flags::RESIZE_QUIRK)
                .unwrap()
                .raw(),
            3
        );
        assert_eq!(Flags::spike(0x20).unwrap().raw(), 0x20);
        assert!(Flags::spike(Flags::WIN32_INPUT_MODE).is_err());
        assert!(Flags::spike(Flags::PASSTHROUGH | 1).is_err());
    }

    #[test]
    fn microsofts_conpty_is_loaded_only_by_its_full_path() {
        let e = Api::dll(Path::new("conpty.dll")).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn the_accounts_environment_is_read_and_its_block_written_back() {
        // reading the account's environment starts nothing: a token and a block
        let vars = account_environment().unwrap();
        assert!(
            vars.iter()
                .any(|(n, _)| n.eq_ignore_ascii_case("SystemRoot"))
        );
        let block = crate::env::windows_block(&crate::env::child_vars(&vars, &Default::default()));
        assert_eq!(block[block.len() - 2..], [0, 0]);
    }

    #[test]
    fn the_system_folder_comes_from_windows() {
        use crate::resolve::Probe;
        let dir = SystemProbe.system_dir().unwrap();
        assert!(crate::resolve::is_absolute(&dir) && dir.to_lowercase().ends_with("system32"));
    }
}

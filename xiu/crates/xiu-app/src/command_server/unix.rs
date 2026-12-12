//! The kernel supplies the peer's UID at connect time. A PID is only a way to
//! look up session evidence. A missing session never upgrades a query to an act.
#[cfg(test)]
mod tests;

use super::{Connection, Dispatcher, Server, linux_policy, serve};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use xiu_command::Caller;

fn uid() -> u32 {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

fn nonce() -> io::Result<u64> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u64::from_ne_bytes(bytes))
}

fn private_dir(path: &Path) -> io::Result<File> {
    let before = fs::symlink_metadata(path)?;
    if !path.is_absolute()
        || !linux_policy::private_dir(uid(), before.uid(), before.mode(), before.is_dir())
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    let opened = dir.metadata()?;
    if (before.dev(), before.ino()) != (opened.dev(), opened.ino())
        || !linux_policy::private_dir(uid(), opened.uid(), opened.mode(), opened.is_dir())
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

// Pin each checked directory across mkdir, bind and cleanup. The socket appears
// at $XDG_RUNTIME_DIR/liminal-xiu/<pid>-<nonce>.sock even for a long runtime path.
fn under(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

struct Endpoint {
    listener: UnixListener,
    _directory: File,
    socket: PathBuf,
    identity: (u64, u64),
}

impl Endpoint {
    fn bind(runtime: Option<&Path>) -> io::Result<Self> {
        let runtime = private_dir(runtime.ok_or(io::ErrorKind::NotFound)?)?;
        let path = under(&runtime).join("liminal-xiu");
        match DirBuilder::new().mode(0o700).create(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            result => result?,
        }
        let directory = private_dir(&path)?;
        let socket =
            under(&directory).join(format!("{}-{:016x}.sock", std::process::id(), nonce()?));
        let listener = UnixListener::bind(&socket)?;
        let meta = fs::symlink_metadata(&socket)?;
        let endpoint = Self {
            listener,
            _directory: directory,
            socket,
            identity: (meta.dev(), meta.ino()),
        };
        endpoint.listener.set_nonblocking(true)?;
        Ok(endpoint)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.socket)
            && meta.file_type().is_socket()
            && (meta.dev(), meta.ino()) == self.identity
        {
            let _ = fs::remove_file(&self.socket);
        }
    }
}

pub(super) fn start(server: &mut Server, dispatch: Dispatcher) -> io::Result<()> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    launch(server, dispatch, Endpoint::bind(runtime.as_deref())?)
}

fn launch(server: &mut Server, dispatch: Dispatcher, endpoint: Endpoint) -> io::Result<()> {
    let endpoint = Arc::new(endpoint);
    for _ in 0..4 {
        let endpoint = endpoint.clone();
        let dispatch = dispatch.clone();
        server.spawn(move |stop| listen(&endpoint.listener, &dispatch, stop))?;
    }
    Ok(())
}

fn listen(listener: &UnixListener, dispatch: &Dispatcher, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        match poll(listener, 40) {
            Ok(0) => continue,
            Ok(events) if events & libc::POLLIN != 0 => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            _ => break,
        }
        match listener.accept() {
            Ok((stream, _)) if stream.set_nonblocking(true).is_ok() => {
                serve(&mut Peer { stream, dispatch }, dispatch, stop);
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(_) => break,
        }
    }
}

fn poll(fd: &impl AsRawFd, timeout: i32) -> io::Result<i16> {
    let mut event = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one initialized pollfd borrows a live descriptor through the call.
    if unsafe { libc::poll(&mut event, 1, timeout) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(event.revents)
}

struct Peer<'a> {
    stream: UnixStream,
    dispatch: &'a Dispatcher,
}

impl Read for Peer<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
}

impl Write for Peer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Connection for Peer<'_> {
    fn caller(&self) -> io::Result<Caller> {
        let peer = credentials(&self.stream)?;
        let owner = uid();
        let same = peer.uid == owner && self.same_session(owner, peer.pid as u32).unwrap_or(false);
        Ok(linux_policy::caller(owner, peer.uid, same))
    }

    fn disconnected(&self) -> bool {
        match poll(&self.stream, 0) {
            Ok(events) => events & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0,
            Err(e) => e.kind() != io::ErrorKind::Interrupted,
        }
    }
}

impl Peer<'_> {
    fn same_session(&self, uid: u32, pid: u32) -> io::Result<bool> {
        let guard = peer_pidfd(&self.stream)?;
        let window = fs::read_to_string("/proc/self/cgroup")?;
        let peer = fs::read_to_string(format!("/proc/{pid}/cgroup"))?;
        let no_logind = matches!(Path::new("/run/systemd/seats").try_exists(), Ok(false));
        let same = linux_policy::same_session(uid, &window, &peer, no_logind, || {
            linux_policy::descends(pid, std::process::id(), self.dispatch.tab_pid(), |pid| {
                let line = fs::read(format!("/proc/{pid}/stat")).ok()?;
                let stat = xiu_pty::procs::stat_of(&line)?;
                (stat.pid == pid).then_some((stat.ppid, stat.session))
            })
        });
        // Kernels with SO_PEERPIDFD can additionally rule out reuse during the lookup.
        Ok(same && guard.as_ref().is_none_or(|fd| matches!(poll(fd, 0), Ok(0))))
    }
}

fn credentials(stream: &UnixStream) -> io::Result<libc::ucred> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most size bytes into an aligned ucred.
    if unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut size,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if size as usize != size_of::<libc::ucred>() || peer.pid <= 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(peer)
}

fn peer_pidfd(stream: &UnixStream) -> io::Result<Option<OwnedFd>> {
    let mut raw = -1_i32;
    let mut size = size_of::<i32>() as libc::socklen_t;
    // SAFETY: the output buffer holds one descriptor, transferred to us on success.
    if unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&raw mut raw).cast(),
            &mut size,
        )
    } != 0
    {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ENOPROTOOPT) {
            Ok(None) // Linux before 6.5 supports SO_PEERCRED alone.
        } else {
            Err(error)
        };
    }
    if size as usize != size_of::<i32>() || raw < 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // SAFETY: getsockopt returned a fresh, owned descriptor.
    Ok(Some(unsafe { OwnedFd::from_raw_fd(raw) }))
}

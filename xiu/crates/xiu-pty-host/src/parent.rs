//! The trusted parent installs a private pipe's *read* end as fd 2 /
//! STD_ERROR_HANDLE. Stream mode has no stderr diagnostics. The parent writes
//! one xiu_stream::spawn::Grant::parent_bytes() immediately, closes its writer
//! and waits for Host::Hello. Only stdin/stdout carry the untrusted stream.
//! Neither a missing grant nor an older parent permits an unsigned fallback.

use std::io::{PipeReader, Read};
use std::path::Path;
use xiu_core::{Deployment, session_url::confine};
use xiu_stream::Client;
use xiu_stream::spawn::{Grant, MAX_PARENT_BYTES};

pub struct Parent {
    pub deployment: Deployment,
    pub grant: Grant,
}

#[cfg(unix)]
fn private_pipe() -> Option<PipeReader> {
    use std::os::fd::AsFd;
    use std::os::unix::fs::FileTypeExt;
    let file = std::fs::File::from(std::io::stderr().as_fd().try_clone_to_owned().ok()?);
    file.metadata()
        .ok()?
        .file_type()
        .is_fifo()
        .then(|| PipeReader::from(std::os::fd::OwnedFd::from(file)))
}

#[cfg(windows)]
fn private_pipe() -> Option<PipeReader> {
    use std::os::windows::io::AsHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    // SAFETY: only reading the type of our inherited standard handle.
    if unsafe { GetFileType(GetStdHandle(STD_ERROR_HANDLE)) } != FILE_TYPE_PIPE {
        return None;
    }
    Some(PipeReader::from(
        std::io::stderr().as_handle().try_clone_to_owned().ok()?,
    ))
}

pub fn inherited(deployment: Deployment) -> Option<Parent> {
    let pipe = private_pipe()?;
    // A broken parent holding its write end open cannot stall the handshake.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("xiu-parent".into())
        .spawn(move || {
            let _ = tx.send(read_grant(pipe));
        })
        .ok()?;
    let grant = rx
        .recv_timeout(xiu_stream::hello::CLIENT_HELLO_WAIT)
        .ok()??;
    Some(Parent { deployment, grant })
}

fn read_grant(reader: impl Read) -> Option<Grant> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_PARENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    Grant::from_parent_bytes(&bytes)
}

impl Parent {
    /// Consume the grant once, before profile lookup or any client-named path.
    pub fn admit_local(self, hello: &Client) -> Result<(), &'static str> {
        if !self.grant.verifies(hello) {
            return Err("invalid spawn token");
        }
        match (self.deployment, self.grant.root()) {
            (Deployment::Desktop, None) => Ok(()),
            (Deployment::Hosted, Some(root)) => {
                let bad_cwd = "invalid session folder";
                let Client::Hello {
                    folder: Some(folder),
                    ..
                } = hello
                else {
                    return Err(bad_cwd);
                };
                let path = Path::new(folder);
                if !path.is_absolute()
                    || !confine(Path::new(root), path).is_ok_and(|cwd| cwd.is_dir())
                {
                    return Err(bad_cwd);
                }
                // A valid signature cannot turn the service account into a
                // client. A future broker must consume the confined handle
                // directly. Never hand the path to the desktop starter.
                Err("hosted sessions require a sandbox")
            }
            _ => Err("parent grant does not match deployment"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_a_complete_bounded_parent_grant_is_read() {
        assert!(read_grant(&[1; 31][..]).is_none());
        assert!(read_grant(&[1; MAX_PARENT_BYTES + 1][..]).is_none());
        let parent = Grant::new([1; 32], "").unwrap();
        let (read, mut write) = std::io::pipe().unwrap();
        write.write_all(&parent.parent_bytes()).unwrap();
        drop(write);
        let grant = read_grant(read).unwrap();
        let hello = parent
            .hello("v".into(), Default::default(), "login".into(), None, vec![])
            .unwrap();
        assert!(grant.verifies(&hello));
    }
}

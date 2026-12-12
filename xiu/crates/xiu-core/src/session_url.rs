//! Session URLs (D61). Only call from a typed action or a verified attach POST.
//! Never extract a session from a query string. Resolution does no DNS lookup,
//! network I/O, process creation or dispatch. A sandbox plan requires a broker.

mod confined;
pub use confined::{Confined, confine};

use crate::Deployment;
use std::path::{Path, PathBuf};
use url::{Host, Url};

/// A trusted per-session grant. A pin covers one host and port. The sandbox's
/// SSH client must verify the peer against this pin before authenticating.
#[derive(Debug)]
pub struct SshGrant<'a> {
    pub host: &'a str,
    pub port: u16,
    pub host_key_sha256: [u8; 32],
}

#[derive(Debug, Default)]
pub struct Grants<'a> {
    pub root: Option<&'a Path>,
    pub ssh: &'a [SshGrant<'a>],
}

/// Keep local profiles distinct from broker-only profiles. The viewer gets the
/// whole HTTPS URL as data, even if it contains another URL as a parameter.
#[derive(Debug)]
pub enum Launch {
    DesktopShell,
    SandboxShell,
    Wsl,
    DesktopFile(PathBuf),
    SandboxFile(Confined),
    DesktopSsh {
        args: Vec<String>,
    },
    SandboxSsh {
        args: Vec<String>,
        host_key_sha256: [u8; 32],
    },
    Viewer(Url),
}

/// Never echo the client's input or disclose host filesystem details.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Syntax,
    Scheme,
    Ungranted,
    Path,
}

pub fn resolve(url: &str, mode: Deployment, grants: &Grants<'_>) -> Result<Launch, Refusal> {
    use Deployment::{Desktop, Hosted};
    if url.chars().any(char::is_control) || url.contains('\\') {
        return Err(Refusal::Syntax);
    }
    let (scheme, body) = url.split_once("://").ok_or(Refusal::Syntax)?;
    match scheme {
        "shell" if body.is_empty() => Ok(match mode {
            Desktop => Launch::DesktopShell,
            Hosted => Launch::SandboxShell,
        }),
        "wsl" if body.is_empty() && mode == Desktop => Ok(Launch::Wsl),
        "shell" | "wsl" => Err(Refusal::Ungranted),
        "ssh" => ssh(body, mode, grants),
        "file" => {
            // This scheme takes a literal UTF-8 path, absolute or relative.
            // No authorities, escapes or URL-library dot-segment normalization.
            if body.is_empty() || body.starts_with("//") || body.contains(['?', '#', '%']) {
                return Err(Refusal::Syntax);
            }
            #[cfg(windows)]
            let body = match body.strip_prefix('/') {
                Some(path) if Path::new(path).is_absolute() => path,
                _ => body,
            };
            match mode {
                Desktop => Ok(Launch::DesktopFile(body.into())),
                Hosted => confine(grants.root.ok_or(Refusal::Ungranted)?, Path::new(body))
                    .map(Launch::SandboxFile),
            }
        }
        "https" => {
            let authority = body.split(['/', '?', '#']).next().unwrap_or_default();
            if authority.is_empty()
                || authority.contains('@')
                || url.chars().any(char::is_whitespace)
            {
                return Err(Refusal::Syntax);
            }
            let parsed = Url::parse(url).map_err(|_| Refusal::Syntax)?;
            // I9 also excludes literal metadata addresses. Use the parsed
            // address so integer, hexadecimal and IPv4-mapped forms agree.
            let ip = match parsed.host().ok_or(Refusal::Syntax)? {
                Host::Ipv4(ip) => Some(ip),
                Host::Ipv6(ip) => ip.to_ipv4_mapped(),
                Host::Domain(_) => None,
            };
            if mode == Hosted && ip.is_some_and(|ip| ip.is_link_local()) {
                return Err(Refusal::Ungranted);
            }
            Ok(Launch::Viewer(parsed))
        }
        _ => Err(Refusal::Scheme),
    }
}

fn ssh(body: &str, mode: Deployment, grants: &Grants<'_>) -> Result<Launch, Refusal> {
    fn valid(name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }
    let (user, endpoint) = body.split_once('@').ok_or(Refusal::Syntax)?;
    let (host, port) = match endpoint.split_once(':') {
        Some((host, digits)) => {
            let port = digits.parse::<u16>().map_err(|_| Refusal::Syntax)?;
            if port == 0 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Refusal::Syntax);
            }
            (host, port)
        }
        None => (endpoint, 22),
    };
    if !valid(user) || !valid(host) {
        return Err(Refusal::Syntax);
    }
    // Separate argv entries for a fixed program, never a shell command.
    let args = vec![
        "-p".into(),
        port.to_string(),
        "--".into(),
        format!("{user}@{host}"),
    ];
    match mode {
        Deployment::Desktop => Ok(Launch::DesktopSsh { args }),
        Deployment::Hosted => {
            let grant = grants
                .ssh
                .iter()
                .find(|g| g.host == host && g.port == port)
                .ok_or(Refusal::Ungranted)?;
            Ok(Launch::SandboxSsh {
                args,
                host_key_sha256: grant.host_key_sha256,
            })
        }
    }
}

#[cfg(test)]
mod tests;

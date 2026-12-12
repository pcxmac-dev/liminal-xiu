//! Protocol 2. One trusted parent, one fresh random key per pty host, one hello.
//! The parent writes [`Grant::parent_bytes`] to a private inherited pipe and closes it.
//! Only the signed hello goes on the client stream. Never forward a client's request
//! to the signer without first authorizing the session, profile and folder.
//!
//! The tag covers the mode/root and the complete framed hello except the tag itself.
//! A host accepts at most one hello. A different host must have a different key.

use crate::frame::{LIST_MAX, TEXT_MAX};
use crate::msg::client;
use crate::{Cells, Client, PROTOCOL, Refused};
use hmac::{Hmac, Mac};
use sha2::Sha256;

const KEY_LEN: usize = 32;
const TAG_LEN: usize = 32;
pub const MAX_PARENT_BYTES: usize = KEY_LEN + TEXT_MAX;

#[derive(Clone, PartialEq, Eq)]
pub struct SpawnToken(pub(crate) [u8; TAG_LEN]);

impl std::fmt::Debug for SpawnToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpawnToken(<redacted>)")
    }
}

/// Parent-only material. An empty root means Desktop. A Hosted parent supplies
/// the absolute UTF-8 session root, independently of all client input.
pub struct Grant {
    key: [u8; KEY_LEN],
    root: String,
}

impl Grant {
    pub fn new(key: [u8; KEY_LEN], root: &str) -> Option<Self> {
        if key == [0; KEY_LEN] || root.len() > TEXT_MAX || root.contains('\0') {
            return None;
        }
        Some(Self {
            key,
            root: root.into(),
        })
    }

    pub fn root(&self) -> Option<&str> {
        (!self.root.is_empty()).then_some(&self.root)
    }

    /// Private pipe only. Never put these bytes on the framed stream, in argv,
    /// in the environment, on disk or in logs.
    pub fn parent_bytes(&self) -> Vec<u8> {
        [&self.key[..], self.root.as_bytes()].concat()
    }

    pub fn from_parent_bytes(bytes: &[u8]) -> Option<Self> {
        let (key, root) = bytes.split_at_checked(KEY_LEN)?;
        Self::new(key.try_into().ok()?, std::str::from_utf8(root).ok()?)
    }

    /// The parent signs exactly what it authorized. Refuse any field that
    /// the stream's generic encoders would otherwise truncate.
    pub fn hello(
        &self,
        version: String,
        size: Cells,
        profile: String,
        folder: Option<String>,
        caps: Vec<String>,
    ) -> Result<Client, Refused> {
        let mut hello = Client::Hello {
            protocol: PROTOCOL,
            version,
            size,
            profile,
            folder,
            caps,
            spawn_token: SpawnToken([0; TAG_LEN]),
        };
        let mac = self
            .mac(&hello)
            .ok_or(Refused::Malformed(client::HELLO, "oversized hello"))?;
        if let Client::Hello { spawn_token, .. } = &mut hello {
            spawn_token.0 = mac.finalize().into_bytes().into();
        }
        Ok(hello)
    }

    fn mac(&self, hello: &Client) -> Option<Hmac<Sha256>> {
        let Client::Hello {
            version,
            profile,
            folder,
            caps,
            ..
        } = hello
        else {
            return None;
        };
        if version.len() > TEXT_MAX
            || profile.len() > TEXT_MAX
            || folder.as_ref().is_some_and(|s| s.len() > TEXT_MAX)
            || caps.len() > LIST_MAX
            || caps.iter().any(|s| s.len() > TEXT_MAX)
        {
            return None;
        }
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).ok()?;
        mac.update(b"xiu/pty/spawn/v2\0");
        mac.update(&(self.root.len() as u32).to_be_bytes());
        mac.update(self.root.as_bytes());
        let wire = hello.encode();
        mac.update(&wire[..wire.len() - TAG_LEN]);
        Some(mac)
    }

    pub fn verifies(&self, hello: &Client) -> bool {
        matches!(hello, Client::Hello { spawn_token, .. }
            if self.mac(hello).is_some_and(|mac| mac.verify_slice(&spawn_token.0).is_ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Agreed;

    #[test]
    fn spawn_token_binds_the_entire_hello_and_parent_grant() {
        let parent = Grant::new([1; KEY_LEN], "/session").unwrap();
        let host = Grant::from_parent_bytes(&parent.parent_bytes()).unwrap();
        let hello = parent
            .hello(
                "v".into(),
                Cells::default(),
                "login".into(),
                Some("/session/here".into()),
                vec!["cap".into()],
            )
            .unwrap();
        assert!(host.verifies(&hello));
        assert!(
            !Grant::new([2; KEY_LEN], "/session")
                .unwrap()
                .verifies(&hello)
        );
        assert!(!Grant::new([1; KEY_LEN], "/other").unwrap().verifies(&hello));
        assert!(!Grant::new([1; KEY_LEN], "").unwrap().verifies(&hello));
        assert!(format!("{hello:?}").contains("SpawnToken(<redacted>)"));
        let encoded = hello.encode();
        let decode = |payload: &[u8]| Client::decode(client::HELLO, payload, &Agreed::none());
        let mut payload = encoded[5..].to_vec();
        assert!(host.verifies(&decode(&payload).unwrap()));
        for i in 0..payload.len() {
            payload[i] ^= 1;
            if let Ok(changed) = decode(&payload) {
                assert!(!host.verifies(&changed), "byte {i} was not signed");
            }
            payload[i] ^= 1;
        }
        for n in 1..=TAG_LEN {
            assert!(decode(&payload[..payload.len() - n]).is_err());
        }
        payload.push(0);
        assert!(decode(&payload).is_err());
    }

    #[test]
    fn grants_and_signed_requests_never_truncate() {
        assert!(Grant::from_parent_bytes(&[1; KEY_LEN - 1]).is_none());
        assert!(Grant::from_parent_bytes(&[0; KEY_LEN]).is_none());
        assert!(Grant::from_parent_bytes(&[1; MAX_PARENT_BYTES + 1]).is_none());
        assert!(Grant::from_parent_bytes(&[255; KEY_LEN + 1]).is_none());
        let parent = Grant::new([1; KEY_LEN], "").unwrap();
        let mut hello = parent
            .hello(
                "v".into(),
                Cells::default(),
                "login".into(),
                Some("a".repeat(TEXT_MAX)),
                vec![],
            )
            .unwrap();
        if let Client::Hello {
            folder: Some(folder),
            ..
        } = &mut hello
        {
            folder.push('x');
        }
        assert!(!parent.verifies(&hello));
        assert!(
            parent
                .hello(
                    "v".into(),
                    Cells::default(),
                    "login".into(),
                    None,
                    vec!["".into(); LIST_MAX + 1]
                )
                .is_err()
        );
    }
}

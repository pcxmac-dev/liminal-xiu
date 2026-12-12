use super::super::tests::test_dispatcher;
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use xiu_command::Status;
use xiu_command::wire::{CALL_DEADLINE, Call, Chunk, Decoder, Direction, Message, Progress};

fn scratch() -> PathBuf {
    let path = std::env::temp_dir().join(format!("xiu-r6-{:016x}", nonce().unwrap()));
    DirBuilder::new().mode(0o700).create(&path).unwrap();
    path
}

#[test]
fn refuses_relative_insecure_or_symlinked_runtime_paths() {
    assert!(Endpoint::bind(None).is_err());
    assert!(Endpoint::bind(Some(Path::new("."))).is_err());
    let runtime = scratch();
    let child = runtime.join("liminal-xiu");
    symlink(&runtime, &child).unwrap();
    assert!(Endpoint::bind(Some(&runtime)).is_err());
    assert!(Endpoint::bind(Some(&child)).is_err());
    fs::remove_file(&child).unwrap();
    fs::create_dir(&child).unwrap();
    fs::set_permissions(&child, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Endpoint::bind(Some(&runtime)).is_err());
    fs::remove_dir(&child).unwrap();
    fs::remove_dir(&runtime).unwrap();
}

#[test]
fn unix_round_trip_checks_peercred_and_drop_removes_socket() {
    let runtime = scratch();
    let endpoint = Endpoint::bind(Some(&runtime)).unwrap();
    let child = runtime.join("liminal-xiu");
    let directory = private_dir(&child).unwrap();
    let entries: Vec<_> = fs::read_dir(&child).unwrap().collect();
    assert_eq!(entries.len(), 1);
    let name = entries[0].as_ref().unwrap().file_name();
    assert_eq!(Some(name.as_os_str()), endpoint.socket.file_name());
    let mut server = Server::default();
    launch(&mut server, test_dispatcher(), endpoint).unwrap();
    let mut client = UnixStream::connect(under(&directory).join(&name)).unwrap();
    client.set_read_timeout(Some(CALL_DEADLINE)).unwrap();
    let peer = credentials(&client).unwrap();
    assert_eq!(peer.uid, uid());
    assert_eq!(peer.pid as u32, std::process::id());
    let call = Call {
        args: vec!["version".into()],
        tab: None,
        folder: vec![],
        size: None,
    };
    client.write_all(&call.encode().unwrap()).unwrap();
    let mut answer = Vec::new();
    client.read_to_end(&mut answer).unwrap();
    let mut decoder = Decoder::new(Direction::Answer);
    let mut bytes = answer.as_slice();
    while !bytes.is_empty() {
        let Progress::Message {
            message: Message::Chunk(chunk),
            consumed,
        } = decoder.push(bytes)
        else {
            panic!("malformed reply")
        };
        bytes = &bytes[consumed..];
        if let Chunk::End(status) = chunk {
            assert_eq!(status, Status::Done);
            assert!(bytes.is_empty());
        }
    }
    decoder.finish().unwrap();
    drop(client);
    drop(server);
    assert!(!child.join(name).try_exists().unwrap());
    fs::remove_dir(&child).unwrap();
    fs::remove_dir(&runtime).unwrap();
}

use super::*;
use crate::tests::{key, record};
use std::sync::{Barrier, atomic::AtomicUsize};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "xiu-glyphs-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> DiskStore {
        DiskStore::open(&self.0).unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn disk_round_trip_rejects_damage_foreign_versions_and_changed_faces() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let source = record(15, 11, 13, 19);
    let strike = source.key.strike;
    let save = || store.save(vec![source.clone()]).unwrap();
    let load = || store.load(&[strike]).unwrap().records;
    save();
    let path = store.path.join(PACK);
    let original = fs::read(&path).unwrap();
    assert_eq!(load()[0].bitmap, source.bitmap);
    assert_eq!(load()[0].count.load(Ordering::Relaxed), 11);
    assert!(
        store
            .load(&[Strike {
                face_hash: face_hash(b"replaced font"),
                ..strike
            }])
            .unwrap()
            .records
            .is_empty()
    );
    let mut damaged = original.clone();
    *damaged.last_mut().unwrap() ^= 1;
    let mut foreign = original.clone();
    // Preserve both the checksumming and framing of a valid older renderer.
    let at = foreign
        .windows(11)
        .position(|s| s == b"\"version\":1")
        .unwrap();
    foreign[at + 10] = b'0';
    let digest = face_hash(&foreign[36..]);
    foreign[4..36].copy_from_slice(&digest);
    for broken in [damaged, original[..original.len() - 1].to_vec(), foreign] {
        fs::write(&path, broken).unwrap();
        assert!(load().is_empty());
        save();
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn two_writers_merge_and_recover_an_interrupted_temp() {
    let scratch = Scratch::new();
    let store = scratch.store();
    fs::write(store.path.join(TEMP), b"incomplete").unwrap();
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        for id in [1, 2] {
            let independent = scratch.store();
            let start = &barrier;
            scope.spawn(move || {
                start.wait();
                independent.save(vec![record(id, id, 8, 16)]).unwrap();
            });
        }
    });
    let loaded = store.load(&[key(0).strike]).unwrap();
    assert_eq!(
        loaded
            .records
            .iter()
            .map(|r| r.count.load(Ordering::Relaxed))
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert!(!store.path.join(TEMP).exists());
}

#[test]
fn persistence_ranks_each_strike_and_bounds_file_and_preload() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut entries = Vec::new();
    let mut strikes = Vec::new();
    for group in 0..3 {
        for id in 0..100 {
            let mut r = Arc::try_unwrap(record(id, id + 1, 80, 80)).ok().unwrap();
            Arc::make_mut(&mut r.key).strike.face_index = group;
            if id == 0 {
                strikes.push(r.key.strike);
            }
            entries.push(Arc::new(r));
        }
    }
    store.save(entries).unwrap();
    let loaded = store.load(&strikes).unwrap();
    assert_eq!(loaded.records.len(), 128);
    assert!(
        loaded
            .records
            .iter()
            .all(|r| r.count.load(Ordering::Relaxed) >= 58)
    );
    assert!(
        loaded
            .records
            .iter()
            .map(|r| r.bitmap.pixels.len())
            .sum::<usize>()
            <= PRELOAD_BYTES
    );
    assert!(fs::metadata(store.path.join(PACK)).unwrap().len() <= PACK_BYTES as u64);
    let one = store.load(&strikes[..1]).unwrap();
    assert!(!one.records.is_empty() && one.records.len() <= PER_STRIKE);
    eprintln!(
        "{} warm glyphs / {} pixel bytes read and verified in {:?}",
        loaded.records.len(),
        loaded
            .records
            .iter()
            .map(|r| r.bitmap.pixels.len())
            .sum::<usize>(),
        loaded.read_time
    );
}

#[test]
fn concurrent_sessions_only_add_uses_since_their_last_checkpoint() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let key = key(1);
    store.save(vec![record(1, 10, 8, 8)]).unwrap();
    let load = || store.load(&[key.strike]).unwrap().records.pop().unwrap();
    let a = load();
    let b = load();
    a.count.store(13, Ordering::Relaxed);
    b.count.store(18, Ordering::Relaxed);
    thread::scope(|s| {
        for r in [&a, &b] {
            let writer = scratch.store();
            s.spawn(move || writer.save(vec![r.clone()]).unwrap());
        }
    });
    store.save(vec![a]).unwrap();
    store.save(vec![b]).unwrap();
    assert_eq!(load().count.load(Ordering::Relaxed), 21);
}

#[test]
fn one_strike_keeps_its_hottest_64_and_each_consumer_has_a_byte_limit() {
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save((1..=90).map(|id| record(id, id, 8, 8)).collect())
        .unwrap();
    let warm = store.load(&[key(0).strike]).unwrap();
    assert_eq!(warm.records.len(), 64);
    assert_eq!(
        warm.records.last().unwrap().count.load(Ordering::Relaxed),
        27
    );
    store
        .save((100..110).map(|id| record(id, 999, 512, 512)).collect())
        .unwrap();
    let warm = store.load(&[key(0).strike]).unwrap();
    assert_eq!(
        warm.records
            .iter()
            .filter(|r| r.bitmap.width == 512)
            .count(),
        3
    );
    assert!(fs::metadata(store.path.join(PACK)).unwrap().len() <= PACK_BYTES as u64 / 2);
}

#[test]
fn unsafe_pack_and_directory_are_refused() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let path = store.path.join(PACK);
    store.save(vec![record(1, 1, 4, 4)]).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o622)).unwrap();
    }
    #[cfg(windows)]
    {
        // Substitute a file inheriting the scratch directory's ordinary ACL.
        let other = scratch.0.join("untrusted");
        fs::copy(&path, &other).unwrap();
        fs::rename(other, &path).unwrap();
    }
    assert_eq!(
        store.load(&[key(0).strike]).err().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        store.save(vec![]).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    let leaf = store.path.clone();
    drop(store);
    #[cfg(windows)]
    {
        fs::remove_dir_all(&leaf).unwrap();
        windows::create_directory_acl(&leaf, "(A;OICI;FW;;;WD)").unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = leaf;
        fs::set_permissions(
            scratch.0.join("xiu/glyphs"),
            fs::Permissions::from_mode(0o777),
        )
        .unwrap();
    }
    assert_eq!(
        DiskStore::open(&scratch.0).err().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
fn periodic_worker_saves_while_idle_and_joins_on_exit() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let r = record(4, 3, 8, 8);
    let worker = Writer::start(scratch.store(), Duration::from_millis(10)).unwrap();
    worker.track(&r);
    let timeout = Instant::now() + Duration::from_secs(5);
    while !store.path.join(PACK).exists() || store.load(&[r.key.strike]).unwrap().records.is_empty()
    {
        assert!(Instant::now() < timeout);
        thread::sleep(Duration::from_millis(5));
    }
    r.count.store(42, Ordering::Relaxed);
    worker.finish().unwrap();
    assert_eq!(
        store.load(&[r.key.strike]).unwrap().records[0]
            .count
            .load(Ordering::Relaxed),
        42
    );
}

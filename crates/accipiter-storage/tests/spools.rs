//! LIM-7.2 and LIM-7.2a: the encrypted spools of the streamed deliveries on the local disk.

#![cfg(test)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{
    DirectoryNotPrivate, PrivateDirectoryCheck, SeededRandomness, Spool, Spools, StoreError,
};
use accipiter_storage::spool::LocalSpools;

/// A process identifier no other test uses.
const PROCESS: u32 = 4242;

const ROOMY: u64 = 1 << 30;

/// Creates directories without asking who may read them, which other tests do.
struct AnyDirectory;

impl PrivateDirectoryCheck for AnyDirectory {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

/// The path of a `storage.local_temp`, removed at the end of the test.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("accipiter-spools-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn of_process(&self, process: u32) -> PathBuf {
        self.0.join("spool").join(process.to_string())
    }

    /// The spools of `process`, which together take at most `max_bytes`.
    fn spools(&self, process: u32, max_bytes: u64) -> LocalSpools {
        let randomness = Arc::new(SeededRandomness::new(u64::from(process)));
        LocalSpools::prepare(&self.0, process, max_bytes, randomness, &AnyDirectory).unwrap()
    }

    /// The files of the spools of `process`, without the lock of its directory.
    fn files(&self, process: u32) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(self.of_process(process))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.ends_with("held"))
            .collect();
        files.sort();
        files
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn part(number: u8) -> Vec<u8> {
    [b"readable content ".as_slice(), &[number; 50]].concat()
}

fn holds(content: &[u8], searched: &[u8]) -> bool {
    content
        .windows(searched.len())
        .any(|bytes| bytes == searched)
}

#[test]
fn lim_7_1_the_parts_are_read_in_the_order_they_were_written() {
    let temporary = Temporary::new();
    let mut spool = temporary.spools(PROCESS, ROOMY).open().unwrap();
    assert_eq!(spool.read(), Ok(None));
    for number in 0..3 {
        spool.write(part(number)).unwrap();
    }
    assert_eq!(spool.read(), Ok(Some(part(0))));
    spool.write(Vec::new()).unwrap();
    for number in 1..3 {
        assert_eq!(spool.read(), Ok(Some(part(number))));
    }
    assert_eq!(spool.read(), Ok(Some(Vec::new())));
    assert_eq!(spool.read(), Ok(None));
    spool.write(part(9)).unwrap();
    assert_eq!(spool.read(), Ok(Some(part(9))));
}

#[test]
fn lim_7_2a_no_byte_on_disk_is_readable_and_two_spools_share_nothing() {
    let temporary = Temporary::new();
    let spools = temporary.spools(PROCESS, ROOMY);
    let mut open: Vec<Box<dyn Spool>> = (0..4).map(|_| spools.open().unwrap()).collect();
    for spool in &mut open {
        spool.write(part(7)).unwrap();
        spool.write(part(7)).unwrap();
    }
    let contents: Vec<Vec<u8>> = temporary
        .files(PROCESS)
        .iter()
        .map(|path| fs::read(path).unwrap())
        .collect();
    assert_eq!(contents.len(), 4);
    let mut sealed = BTreeSet::new();
    for content in &contents {
        assert!(!holds(content, b"readable"));
        assert!(!holds(content, &[7; 8]));
        let (first, second) = content.split_at(content.len() / 2);
        sealed.insert(first[8..].to_vec());
        sealed.insert(second[8..].to_vec());
    }
    assert_eq!(sealed.len(), 8, "the same part, encrypted eight ways");
}

#[test]
fn lim_7_2_a_spool_is_deleted_and_its_room_given_back_when_its_request_ends() {
    let temporary = Temporary::new();
    let spools = temporary.spools(PROCESS, 200);
    let mut first = spools.open().unwrap();
    first.write(part(1)).unwrap();
    first.write(part(2)).unwrap();
    let mut second = spools.open().unwrap();
    assert_eq!(second.write(part(3)), Err(StoreError::Full));
    assert_eq!(temporary.files(PROCESS).len(), 2);
    drop(first);
    assert_eq!(temporary.files(PROCESS).len(), 1);
    let mut third = spools.open().unwrap();
    third.write(part(3)).unwrap();
    drop((second, third));
    assert_eq!(temporary.files(PROCESS), Vec::<PathBuf>::new());
}

#[test]
fn lim_7_2a_the_cap_counts_what_the_encryption_adds() {
    let temporary = Temporary::new();
    let content = part(1);
    let taken = u64::try_from(content.len()).unwrap() + 8 + 16;
    let write = |max_bytes| {
        let mut spool = temporary.spools(PROCESS, max_bytes).open().unwrap();
        spool.write(content.clone())
    };
    assert_eq!(write(taken), Ok(()));
    assert_eq!(write(taken - 1), Err(StoreError::Full));
}

#[test]
fn lim_7_2a_a_part_changed_on_disk_is_never_delivered() {
    let temporary = Temporary::new();
    let spools = temporary.spools(PROCESS, ROOMY);
    for changed in [0, 7, 8, 40] {
        let mut spool = spools.open().unwrap();
        spool.write(part(1)).unwrap();
        let path = temporary.files(PROCESS).pop().unwrap();
        let mut content = fs::read(&path).unwrap();
        content[changed] ^= 0x40;
        fs::write(&path, content).unwrap();
        assert_eq!(spool.read(), Err(StoreError::Unavailable), "{changed}");
    }
}

#[test]
fn lim_7_2a_a_spool_that_cannot_be_created_is_unavailable() {
    let temporary = Temporary::new();
    let spools = temporary.spools(PROCESS, ROOMY);
    fs::remove_dir_all(temporary.of_process(PROCESS)).unwrap();
    assert_eq!(spools.open().err(), Some(StoreError::Unavailable));
}

#[test]
fn lim_7_2a_the_directory_of_a_process_that_no_longer_runs_is_deleted_and_a_live_one_is_left() {
    let temporary = Temporary::new();
    let mut live = temporary.spools(1, ROOMY).open().unwrap();
    live.write(part(1)).unwrap();
    let killed = temporary.of_process(2);
    fs::create_dir(&killed).unwrap();
    fs::write(killed.join("held"), []).unwrap();
    fs::write(killed.join("0123"), b"encrypted").unwrap();
    let starting = temporary.of_process(3);
    fs::create_dir(&starting).unwrap();
    let _spools = temporary.spools(PROCESS, ROOMY);
    assert!(!killed.exists());
    assert!(starting.is_dir(), "its process is still starting");
    assert_eq!(live.read(), Ok(Some(part(1))));
    assert_eq!(temporary.files(1).len(), 1);
}

#[test]
fn lim_7_2a_two_processes_with_one_identifier_share_the_directory_and_never_a_file() {
    let temporary = Temporary::new();
    let first = temporary.spools(PROCESS, ROOMY);
    let randomness = Arc::new(SeededRandomness::new(1));
    let second = LocalSpools::prepare(&temporary.0, PROCESS, ROOMY, randomness, &AnyDirectory);
    let mut kept = first.open().unwrap();
    kept.write(part(1)).unwrap();
    let other = second.as_ref().unwrap().open().unwrap();
    assert_eq!(temporary.files(PROCESS).len(), 2);
    drop((other, second));
    assert_eq!(temporary.files(PROCESS).len(), 1);
    assert_eq!(kept.read(), Ok(Some(part(1))));
    drop(first);
    assert_eq!(temporary.files(PROCESS).len(), 1, "the spool holds it");
    drop(kept);
    assert!(!temporary.of_process(PROCESS).exists());
}

#[cfg(unix)]
#[test]
fn lim_7_2a_the_directory_and_its_files_belong_only_to_accipiter() {
    use std::os::unix::fs::PermissionsExt;

    use accipiter_storage::PlatformDirectoryCheck;

    let temporary = Temporary::new();
    let randomness = Arc::new(SeededRandomness::new(1));
    let prepare = |randomness| {
        LocalSpools::prepare(
            &temporary.0,
            PROCESS,
            ROOMY,
            randomness,
            &PlatformDirectoryCheck,
        )
    };
    let spools = prepare(randomness.clone()).unwrap();
    let _spool = spools.open().unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&temporary.of_process(PROCESS)), 0o700);
    assert_eq!(mode(&temporary.files(PROCESS)[0]), 0o600);
    let shared = fs::Permissions::from_mode(0o755);
    fs::set_permissions(temporary.of_process(PROCESS), shared).unwrap();
    assert!(prepare(randomness).is_err());
}

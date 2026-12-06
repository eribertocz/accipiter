//! EXD-3.5 and TEC-1.7: the check that the temporary directory of a worker process belongs only
//! to Accipiter, on Linux, macOS and Windows.

#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{DirectoryNotPrivate, PrivateDirectoryCheck};
use accipiter_storage::PlatformDirectoryCheck;

/// A new, empty directory that only its owner can read.
fn directory(test: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "accipiter-private-{}-{number}-{test}",
        std::process::id()
    ));
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir(&path).unwrap();
    restrict(&path);
    path
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn restrict(path: &Path) {
    set_mode(path, 0o700);
}

/// Runs `icacls` on `path` with `arguments`.
#[cfg(windows)]
fn icacls(path: &Path, arguments: &[&str]) {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "icacls {arguments:?}: {output:?}");
}

/// The account that runs the tests, as `domain\\user`.
#[cfg(windows)]
fn current_user() -> String {
    let output = std::process::Command::new("whoami").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Lets only the current user, `SYSTEM` and `Administrators` reach `path`.
#[cfg(windows)]
fn restrict(path: &Path) {
    let user = current_user();
    icacls(path, &["/setowner", &user]);
    let grants: Vec<String> = [user.as_str(), "*S-1-5-18", "*S-1-5-32-544"]
        .iter()
        .map(|identifier| format!("{identifier}:(OI)(CI)F"))
        .collect();
    let mut arguments = vec!["/inheritance:r", "/grant:r"];
    arguments.extend(grants.iter().map(String::as_str));
    icacls(path, &arguments);
}

#[test]
fn exd_3_5_a_directory_only_accipiter_reads_is_private() {
    let path = directory("private");
    assert_eq!(PlatformDirectoryCheck.check(&path), Ok(()));
    assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
}

#[test]
fn exd_3_5_a_missing_directory_is_refused() {
    let path = directory("missing").join("absent");
    assert_eq!(
        PlatformDirectoryCheck.check(&path),
        Err(DirectoryNotPrivate)
    );
}

#[test]
fn exd_3_5_a_file_is_refused() {
    let path = directory("file").join("file");
    fs::write(&path, b"x").unwrap();
    assert_eq!(
        PlatformDirectoryCheck.check(&path),
        Err(DirectoryNotPrivate)
    );
}

#[cfg(unix)]
#[test]
fn exd_3_5_a_directory_with_a_group_or_other_bit_is_refused() {
    for mode in [0o710, 0o750, 0o701, 0o705, 0o740, 0o704, 0o720, 0o702] {
        let path = directory("mode");
        set_mode(&path, mode);
        assert_eq!(
            PlatformDirectoryCheck.check(&path),
            Err(DirectoryNotPrivate),
            "{mode:o}"
        );
    }
}

#[cfg(windows)]
#[test]
fn exd_3_5_a_directory_another_identifier_may_read_is_refused() {
    for identifier in ["*S-1-1-0", "*S-1-5-32-545"] {
        let path = directory("acl");
        icacls(&path, &["/grant", &format!("{identifier}:R")]);
        assert_eq!(
            PlatformDirectoryCheck.check(&path),
            Err(DirectoryNotPrivate),
            "{identifier}"
        );
    }
}

#[test]
fn exd_3_5_a_directory_is_created_private_inside_a_private_one() {
    let parent = directory("create");
    let path = parent.join("worker");
    assert_eq!(PlatformDirectoryCheck.create(&path), Ok(()));
    assert!(path.is_dir());
    assert_eq!(PlatformDirectoryCheck.create(&path), Ok(()));
}

#[test]
fn exd_3_5_a_directory_without_its_parent_is_not_created() {
    let path = directory("orphan").join("absent").join("worker");
    assert_eq!(
        PlatformDirectoryCheck.create(&path),
        Err(DirectoryNotPrivate)
    );
}

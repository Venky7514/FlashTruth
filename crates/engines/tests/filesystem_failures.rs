use flashtruth_core::*;
use flashtruth_engines::workloads;
fn config() -> Config {
    Config {
        file_mib: 1,
        write_budget_mib: 1,
        memory_mib: 1,
        block_kib: 4,
        threads: 1,
        ..Config::default()
    }
}
#[test]
fn existing_file_cannot_be_used_as_work_directory() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("important.txt");
    std::fs::write(&file, b"must remain untouched").unwrap();
    for test in [
        Test::FileCopy,
        Test::FileCompress,
        Test::FileExtract,
        Test::SmallFiles,
    ] {
        let job = Job {
            test,
            config: config(),
            directory: file.clone(),
        };
        assert!(workloads::run(&job, &Cancellation::default(), &mut |_| {}).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"must remain untouched");
    }
}
#[cfg(unix)]
#[test]
fn unwritable_directory_fails_without_changing_user_files() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("important.txt");
    std::fs::write(&file, b"keep").unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    let job = Job {
        test: Test::FileCopy,
        config: config(),
        directory: dir.path().into(),
    };
    let result = workloads::run(&job, &Cancellation::default(), &mut |_| {});
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // Root can bypass POSIX mode bits; only assert PermissionDenied when enforced.
    if let Err(Error::Io(error)) = result {
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    } else {
        assert!(
            unsafe { libc::geteuid() } == 0,
            "unprivileged process unexpectedly bypassed directory permissions"
        );
    }
    assert_eq!(std::fs::read(file).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

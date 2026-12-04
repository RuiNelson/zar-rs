use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::time::{Duration, SystemTime};

pub(crate) const MAX_ARCHIVES: usize = 1024;
const MAX_DIRECTORY_ENTRIES: usize = 8192;
const MAX_USER_STORAGE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_STAGING_BYTES: u64 = 128 * 1024 * 1024;

pub fn cleanup_user_staging(root: &Dir) -> io::Result<()> {
    let mut failure = None;
    for (index, entry) in root.entries()?.enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES {
            return Err(io::Error::other("too many user directories"));
        }
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(username) = name.strip_prefix("user_") else {
            continue;
        };
        if !crate::portable_username(username) || !entry.file_type()?.is_dir() {
            continue;
        }
        let result = root
            .open_dir_nofollow(name)
            .and_then(|directory| cleanup_uploads(&directory));
        if let Err(error) = result {
            failure.get_or_insert(error);
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub fn cleanup_uploads(directory: &Dir) -> io::Result<()> {
    for (index, entry) in directory.entries()?.enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES {
            return Err(io::Error::other("too many directory entries"));
        }
        let entry = entry?;
        let filename = entry.file_name();
        let Some(name) = filename.to_str() else {
            continue;
        };
        let Some(id) = name.strip_prefix(".zar-upload-") else {
            continue;
        };
        if !crate::journal::valid_id(id) || !entry.file_type()?.is_file() {
            continue;
        }
        let modified = entry.metadata()?.modified()?.into_std();
        if SystemTime::now()
            .duration_since(modified)
            .is_ok_and(|age| age >= Duration::from_secs(24 * 60 * 60))
        {
            directory.remove_file(name)?;
        }
    }
    Ok(())
}

fn upload_staging_name(id: &str) -> io::Result<String> {
    if !crate::journal::valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid upload staging ID",
        ));
    }
    Ok(format!(".zar-upload-{id}"))
}

pub fn stage_upload(directory: &Dir, id: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = upload_staging_name(id)?;
    check_storage_limits(
        directory,
        bytes.len() as u64,
        MAX_USER_STORAGE_BYTES,
        MAX_STAGING_BYTES,
    )?;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = directory.open_with(&temporary, &options)?.into_std();
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| crate::journal::sync_directory(directory));
    if result.is_err() {
        drop(file);
        let _ = directory.remove_file(&temporary);
    }
    result
}

fn check_storage_limits(
    directory: &Dir,
    incoming: u64,
    max_storage: u64,
    max_staging: u64,
) -> io::Result<()> {
    let mut total = incoming;
    let mut staging = incoming;
    for (index, entry) in directory.entries()?.enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES {
            return Err(io::Error::other("too many directory entries"));
        }
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let is_staging = name
            .strip_prefix(".zar-upload-")
            .is_some_and(crate::journal::valid_id);
        if !(is_staging || portable_archive_name(name)) || !entry.file_type()?.is_file() {
            continue;
        }
        let size = entry.metadata()?.len();
        total = total
            .checked_add(size)
            .ok_or_else(|| io::Error::other("storage size overflow"))?;
        if is_staging {
            staging = staging
                .checked_add(size)
                .ok_or_else(|| io::Error::other("staging size overflow"))?;
        }
    }
    if total > max_storage || staging > max_staging {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "user storage limit exceeded",
        ));
    }
    Ok(())
}

pub fn publish_staged(directory: &Dir, id: &str, name: &str) -> io::Result<()> {
    if !portable_archive_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid archive name",
        ));
    }
    directory.hard_link(upload_staging_name(id)?, directory, name)?;
    crate::journal::sync_directory(directory)
}

pub fn link_archive(directory: &Dir, source: &str, destination: &str) -> io::Result<()> {
    if !portable_archive_name(source) || !portable_archive_name(destination) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid archive name",
        ));
    }
    directory.hard_link(source, directory, destination)?;
    crate::journal::sync_directory(directory)
}

pub fn remove_staging(directory: &Dir, id: &str) -> io::Result<()> {
    directory.remove_file(upload_staging_name(id)?)
}

pub fn replace_with_staged(directory: &Dir, id: &str, name: &str) -> io::Result<()> {
    if !portable_archive_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid archive name",
        ));
    }
    directory.rename(upload_staging_name(id)?, directory, name)?;
    crate::journal::sync_directory(directory)
}

pub fn snapshot(directory: &Dir, name: &str, max_bytes: u64) -> io::Result<Vec<u8>> {
    if !portable_archive_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid archive name",
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut file = directory.open_with(name, &options)?.into_std();
    let before = file.metadata()?;
    if !before.is_file() || before.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid archive file or size",
        ));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    let changed = before.len() != after.len()
        || before.modified()? != after.modified()?
        || bytes.len() as u64 != after.len();
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        changed || before.ctime() != after.ctime() || before.ctime_nsec() != after.ctime_nsec()
    };
    if changed || bytes.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "archive changed during snapshot",
        ));
    }
    Ok(bytes)
}

pub fn portable_archive_name(name: &str) -> bool {
    if name.len() > 255
        || !name.to_ascii_lowercase().ends_with(".zar")
        || name.ends_with(' ')
        || name.ends_with('.')
        || name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let numbered_device = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{00b9}"
                    | "\u{00b2}"
                    | "\u{00b3}"
            )
        });
    !stem.is_empty()
        && !numbered_device
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
}

pub fn list(directory: &Dir) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for (index, entry) in directory.entries()?.enumerate() {
        if index == MAX_DIRECTORY_ENTRIES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "too many directory entries",
            ));
        }
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 filename"))?;
        if !name.to_ascii_lowercase().ends_with(".zar") {
            continue;
        }
        if !portable_archive_name(&name) || !seen.insert(name.to_lowercase()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid or conflicting archive name",
            ));
        }
        if names.len() == MAX_ARCHIVES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "too many archives",
            ));
        }
        names.push(name);
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_limits_include_existing_archives_and_staging() {
        let temp = tempfile::tempdir().unwrap();
        let root = Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()).unwrap();
        std::fs::write(temp.path().join("archive.zar"), b"12345").unwrap();
        std::fs::write(
            temp.path()
                .join(".zar-upload-0123456789abcdef0123456789abcdef"),
            b"1234",
        )
        .unwrap();
        assert!(check_storage_limits(&root, 1, 10, 5).is_ok());
        assert_eq!(
            check_storage_limits(&root, 2, 10, 10).unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
        assert_eq!(
            check_storage_limits(&root, 2, 20, 5).unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
    }
    use cap_std::ambient_authority;
    use std::fs;

    #[test]
    fn cleanup_sweeps_only_expired_user_staging_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        for directory in ["user_alice", "user_removed", "other"] {
            fs::create_dir(temp.path().join(directory)).unwrap();
        }
        let old_name = ".zar-upload-11111111111111111111111111111111";
        let recent_name = ".zar-upload-22222222222222222222222222222222";
        for directory in ["user_alice", "user_removed", "other"] {
            let old = temp.path().join(directory).join(old_name);
            fs::write(&old, b"old").unwrap();
            fs::File::options()
                .write(true)
                .open(old)
                .unwrap()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60)),
                )
                .unwrap();
        }
        fs::write(temp.path().join("user_alice").join(recent_name), b"recent").unwrap();
        fs::write(
            temp.path().join("user_alice/.zar-upload-invalid"),
            b"unrelated",
        )
        .unwrap();
        cleanup_user_staging(&root).unwrap();
        assert!(!temp.path().join("user_alice").join(old_name).exists());
        assert!(!temp.path().join("user_removed").join(old_name).exists());
        assert!(temp.path().join("other").join(old_name).exists());
        assert!(temp.path().join("user_alice").join(recent_name).exists());
        assert!(temp.path().join("user_alice/.zar-upload-invalid").exists());
    }

    #[test]
    fn publishes_without_overwriting_or_leaving_staging_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        let first = "11111111111111111111111111111111";
        let second = "22222222222222222222222222222222";
        stage_upload(&root, first, b"first").unwrap();
        assert!(stage_upload(&root, first, b"overwritten").is_err());
        publish_staged(&root, first, "data.zar").unwrap();
        remove_staging(&root, first).unwrap();
        stage_upload(&root, second, b"second").unwrap();
        assert!(publish_staged(&root, second, "data.zar").is_err());
        remove_staging(&root, second).unwrap();
        assert_eq!(fs::read(temp.path().join("data.zar")).unwrap(), b"first");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        assert!(publish_staged(&root, first, "../escape.zar").is_err());
        assert!(stage_upload(&root, "../escape", b"bad").is_err());
    }

    #[test]
    fn archive_link_does_not_replace_destination() {
        let temp = tempfile::tempdir().unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        fs::write(temp.path().join("source.zar"), b"source").unwrap();
        fs::write(temp.path().join("existing.zar"), b"existing").unwrap();
        assert!(link_archive(&root, "source.zar", "existing.zar").is_err());
        assert_eq!(
            fs::read(temp.path().join("existing.zar")).unwrap(),
            b"existing"
        );
        link_archive(&root, "source.zar", "destination.zar").unwrap();
        assert_eq!(
            fs::read(temp.path().join("destination.zar")).unwrap(),
            b"source"
        );
        assert!(link_archive(&root, "../source.zar", "invalid.zar").is_err());
    }

    #[test]
    fn replaces_archive_with_complete_staged_data() {
        let temp = tempfile::tempdir().unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        fs::write(temp.path().join("data.zar"), b"old").unwrap();
        let id = "33333333333333333333333333333333";
        stage_upload(&root, id, b"new").unwrap();
        assert_eq!(fs::read(temp.path().join("data.zar")).unwrap(), b"old");
        replace_with_staged(&root, id, "data.zar").unwrap();
        assert_eq!(fs::read(temp.path().join("data.zar")).unwrap(), b"new");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn interrupted_publication_preserves_evidence_and_never_reports_failed() {
        const ROOT_VARIABLE: &str = "ZARSERVER_UPLOAD_CRASH_TEST_ROOT";
        const PHASE_VARIABLE: &str = "ZARSERVER_UPLOAD_CRASH_TEST_PHASE";
        const ID: &str = "1234567890abcdef1234567890abcdef";
        if let Some(root) = std::env::var_os(ROOT_VARIABLE) {
            let directory = Dir::open_ambient_dir(root, ambient_authority()).unwrap();
            let journal = crate::journal::Journal::default();
            let operation = journal.begin(&directory, "alice", ID).unwrap();
            operation.prepared().unwrap();
            stage_upload(&directory, ID, b"complete archive").unwrap();
            if std::env::var(PHASE_VARIABLE).unwrap() == "published" {
                operation.publishing().unwrap();
                publish_staged(&directory, ID, "data.zar").unwrap();
            }
            std::process::exit(0);
        }

        for (phase, expected) in [
            ("staged", crate::journal::Status::Failed),
            ("published", crate::journal::Status::Unknown),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archives::tests::interrupted_publication_preserves_evidence_and_never_reports_failed",
                ])
                .env(ROOT_VARIABLE, temp.path())
                .env(PHASE_VARIABLE, phase)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
            assert_eq!(
                crate::journal::Journal::default()
                    .status(&directory, "alice", ID)
                    .unwrap(),
                expected
            );
            assert_eq!(
                fs::read(temp.path().join(format!(".zar-upload-{ID}"))).unwrap(),
                b"complete archive"
            );
            assert_eq!(temp.path().join("data.zar").exists(), phase == "published");
        }
    }

    #[test]
    fn interrupted_archive_rename_remains_unknown() {
        const ROOT_VARIABLE: &str = "ZARSERVER_RENAME_CRASH_TEST_ROOT";
        const PHASE_VARIABLE: &str = "ZARSERVER_RENAME_CRASH_TEST_PHASE";
        const ID: &str = "abcdefabcdefabcdefabcdefabcdefab";
        if let Some(root) = std::env::var_os(ROOT_VARIABLE) {
            let directory = Dir::open_ambient_dir(root, ambient_authority()).unwrap();
            let journal = crate::journal::Journal::default();
            let operation = journal.begin(&directory, "alice", ID).unwrap();
            operation.prepared().unwrap();
            operation.publishing().unwrap();
            link_archive(&directory, "source.zar", "destination.zar").unwrap();
            if std::env::var(PHASE_VARIABLE).unwrap() == "removed" {
                directory.remove_file("source.zar").unwrap();
                crate::journal::sync_directory(&directory).unwrap();
            }
            std::process::exit(0);
        }
        for phase in ["linked", "removed"] {
            let temp = tempfile::tempdir().unwrap();
            fs::write(temp.path().join("source.zar"), b"archive").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archives::tests::interrupted_archive_rename_remains_unknown",
                ])
                .env(ROOT_VARIABLE, temp.path())
                .env(PHASE_VARIABLE, phase)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
            assert_eq!(
                crate::journal::Journal::default()
                    .status(&directory, "alice", ID)
                    .unwrap(),
                crate::journal::Status::Unknown
            );
            assert_eq!(
                fs::read(temp.path().join("destination.zar")).unwrap(),
                b"archive"
            );
            assert_eq!(temp.path().join("source.zar").exists(), phase == "linked");
        }
    }

    #[test]
    fn lists_only_portable_regular_archives() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("b.ZAR"), []).unwrap();
        fs::write(temp.path().join("a.zar"), []).unwrap();
        fs::write(temp.path().join("other.txt"), []).unwrap();
        fs::create_dir(temp.path().join("folder.zar")).unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        assert_eq!(list(&root).unwrap(), ["a.zar", "b.ZAR"]);
        fs::write(temp.path().join("CON.zar"), []).unwrap();
        assert!(list(&root).is_err());
    }

    #[test]
    fn rejects_nonportable_names() {
        for name in [
            "CON.zar",
            "com1.ZAR",
            "con .zar",
            "CONIN$.zar",
            "lpt\u{00b9}.zar",
            "../a.zar",
            "foo:bar.zar",
            "foo?.zar",
            ".zar",
            "x.txt",
        ] {
            assert!(!portable_archive_name(name), "{name}");
        }
        assert!(portable_archive_name("archive.zar"));
    }

    #[test]
    fn snapshot_checks_name_size_and_file_type() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("file.zar"), b"content").unwrap();
        fs::create_dir(temp.path().join("folder.zar")).unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        assert_eq!(snapshot(&root, "file.zar", 7).unwrap(), b"content");
        assert!(snapshot(&root, "file.zar", 6).is_err());
        assert!(snapshot(&root, "folder.zar", 100).is_err());
        assert!(snapshot(&root, "../file.zar", 100).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn ignores_links_and_rejects_case_collisions() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("file.zar"), []).unwrap();
        symlink("file.zar", temp.path().join("link.zar")).unwrap();
        let root = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        assert_eq!(list(&root).unwrap(), ["file.zar"]);
        assert!(snapshot(&root, "link.zar", 100).is_err());
        fs::write(temp.path().join("FILE.ZAR"), []).unwrap();
        assert!(list(&root).is_err());
    }
}

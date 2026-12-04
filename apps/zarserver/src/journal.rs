use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use std::collections::HashSet;
use std::io::{self, Write};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

const JOURNAL_DIRECTORY: &str = ".zar-operations";
const MAX_OPERATIONS: usize = 4096;
const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const STORAGE_LOCK: &str = ".zarserver.lock";

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    InProgress,
    Committed,
    Failed,
    Unknown,
}

pub fn lock_storage(directory: &Dir) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = directory.open_with(STORAGE_LOCK, &options)?.into_std();
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid storage lock",
        ));
    }
    file.try_lock()
        .map_err(|error| io::Error::other(format!("user storage is already locked: {error}")))?;
    Ok(file)
}

pub fn sync_directory(directory: &Dir) -> io::Result<()> {
    #[cfg(windows)]
    {
        use cap_fs_ext::OpenOptionsMaybeDirExt;
        let mut options = OpenOptions::new();
        options.write(true).maybe_dir(true);
        directory.open_with(".", &options)?.sync_all()
    }
    #[cfg(not(windows))]
    {
        let mut options = OpenOptions::new();
        options.read(true);
        directory.open_with(".", &options)?.sync_all()
    }
}

#[derive(Default)]
pub struct Journal {
    active: Mutex<HashSet<(String, String)>>,
}

pub struct Operation<'a> {
    journal: &'a Journal,
    directory: Dir,
    owner: String,
    id: String,
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn marker(directory: &Dir, name: &str) -> io::Result<bool> {
    match directory.symlink_metadata(name) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid operation record",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn create_marker(directory: &Dir, name: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    let mut file = directory.open_with(name, &options)?.into_std();
    file.write_all(b"zar-operation-v1\n")?;
    file.sync_all()?;
    sync_directory(directory)?;
    Ok(())
}

impl Journal {
    pub fn begin<'a>(
        &'a self,
        user_directory: &Dir,
        owner: &str,
        id: &str,
    ) -> io::Result<Operation<'a>> {
        if !valid_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid operation ID",
            ));
        }
        match user_directory.create_dir(JOURNAL_DIRECTORY) {
            Ok(()) => sync_directory(user_directory)?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        let directory = user_directory.open_dir_nofollow(JOURNAL_DIRECTORY)?;
        let mut active = self
            .active
            .lock()
            .map_err(|_| io::Error::other("operation journal unavailable"))?;
        for entry in directory.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(expired_id) = name.strip_suffix(".pending") else {
                continue;
            };
            if !valid_id(expired_id) || active.contains(&(owner.to_owned(), expired_id.to_owned()))
            {
                continue;
            }
            let metadata = entry.metadata()?;
            if metadata.is_file()
                && SystemTime::now()
                    .duration_since(metadata.modified()?.into_std())
                    .is_ok_and(|age| age >= RETENTION)
            {
                match directory.remove_file(format!("{expired_id}.prepared")) {
                    Ok(()) => sync_directory(&directory)?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
                match directory.remove_file(format!("{expired_id}.publishing")) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
                match directory.remove_file(format!("{expired_id}.committed")) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
                match directory.remove_file(format!("{expired_id}.failed")) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
                directory.remove_file(name)?;
            }
        }
        if directory.entries()?.take(MAX_OPERATIONS + 1).count() > MAX_OPERATIONS - 4 {
            return Err(io::Error::other("operation journal is full"));
        }
        create_marker(&directory, &format!("{id}.pending"))?;
        active.insert((owner.to_owned(), id.to_owned()));
        Ok(Operation {
            journal: self,
            directory,
            owner: owner.to_owned(),
            id: id.to_owned(),
        })
    }

    pub fn status(&self, user_directory: &Dir, owner: &str, id: &str) -> io::Result<Status> {
        if !valid_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid operation ID",
            ));
        }
        let directory = match user_directory.open_dir_nofollow(JOURNAL_DIRECTORY) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Status::Unknown),
            Err(error) => return Err(error),
        };
        let active = self
            .active
            .lock()
            .map_err(|_| io::Error::other("operation journal unavailable"))?;
        let pending = format!("{id}.pending");
        if !marker(&directory, &pending)? {
            return Ok(Status::Unknown);
        }
        let metadata = directory.symlink_metadata(&pending)?;
        if !active.contains(&(owner.to_owned(), id.to_owned()))
            && SystemTime::now()
                .duration_since(metadata.modified()?.into_std())
                .is_ok_and(|age| age >= RETENTION)
        {
            return Ok(Status::Unknown);
        }
        if marker(&directory, &format!("{id}.committed"))? {
            Ok(Status::Committed)
        } else if marker(&directory, &format!("{id}.failed"))? {
            Ok(Status::Failed)
        } else if active.contains(&(owner.to_owned(), id.to_owned())) {
            Ok(Status::InProgress)
        } else if marker(&directory, &format!("{id}.prepared"))?
            && !marker(&directory, &format!("{id}.publishing"))?
        {
            Ok(Status::Failed)
        } else {
            Ok(Status::Unknown)
        }
    }
}

impl Operation<'_> {
    pub fn prepared(&self) -> io::Result<()> {
        create_marker(&self.directory, &format!("{}.prepared", self.id))
    }

    pub fn publishing(&self) -> io::Result<()> {
        create_marker(&self.directory, &format!("{}.publishing", self.id))
    }

    pub fn committed(&self) -> io::Result<()> {
        create_marker(&self.directory, &format!("{}.committed", self.id))
    }

    pub fn failed(&self) -> io::Result<()> {
        create_marker(&self.directory, &format!("{}.failed", self.id))
    }
}

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.journal.active.lock() {
            active.remove(&(self.owner.clone(), self.id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_std::ambient_authority;

    #[test]
    fn storage_lock_excludes_other_server_instances() {
        let temp = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        let lock = lock_storage(&directory).unwrap();
        assert!(lock_storage(&directory).is_err());
        drop(lock);
        lock_storage(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn writable_directory_handle_can_sync() {
        use cap_fs_ext::OpenOptionsMaybeDirExt;
        let temp = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        let mut options = OpenOptions::new();
        options.write(true).maybe_dir(true);
        directory
            .open_with(".", &options)
            .unwrap()
            .sync_all()
            .unwrap();
    }

    #[test]
    fn status_survives_restart_without_inventing_failures() {
        let temp = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let journal = Journal::default();
        assert_eq!(
            journal.status(&directory, "alice", id).unwrap(),
            Status::Unknown
        );
        let operation = journal.begin(&directory, "alice", id).unwrap();
        assert_eq!(
            journal.status(&directory, "alice", id).unwrap(),
            Status::InProgress
        );
        assert!(journal.begin(&directory, "alice", id).is_err());
        assert_eq!(
            Journal::default().status(&directory, "alice", id).unwrap(),
            Status::Unknown
        );
        operation.committed().unwrap();
        drop(operation);
        assert_eq!(
            Journal::default().status(&directory, "alice", id).unwrap(),
            Status::Committed
        );
        assert!(journal.status(&directory, "alice", "../bad").is_err());
    }

    #[test]
    fn interrupted_operations_are_failed_only_before_publication() {
        let temp = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
        let journal = Journal::default();
        let receiving = "11111111111111111111111111111111";
        let operation = journal.begin(&directory, "alice", receiving).unwrap();
        operation.prepared().unwrap();
        assert_eq!(
            journal.status(&directory, "alice", receiving).unwrap(),
            Status::InProgress
        );
        drop(operation);
        assert_eq!(
            Journal::default()
                .status(&directory, "alice", receiving)
                .unwrap(),
            Status::Failed
        );

        let publishing = "22222222222222222222222222222222";
        let operation = journal.begin(&directory, "alice", publishing).unwrap();
        operation.prepared().unwrap();
        operation.publishing().unwrap();
        drop(operation);
        assert_eq!(
            Journal::default()
                .status(&directory, "alice", publishing)
                .unwrap(),
            Status::Unknown
        );
    }

    #[test]
    fn interrupted_process_preserves_phase_for_recovery() {
        const ROOT_VARIABLE: &str = "ZARSERVER_JOURNAL_CRASH_TEST_ROOT";
        const PHASE_VARIABLE: &str = "ZARSERVER_JOURNAL_CRASH_TEST_PHASE";
        if let Some(root) = std::env::var_os(ROOT_VARIABLE) {
            let directory = Dir::open_ambient_dir(root, ambient_authority()).unwrap();
            let phase = std::env::var(PHASE_VARIABLE).unwrap();
            let id = if phase == "prepared" {
                "33333333333333333333333333333333"
            } else {
                "44444444444444444444444444444444"
            };
            let journal = Journal::default();
            let operation = journal.begin(&directory, "alice", id).unwrap();
            operation.prepared().unwrap();
            if phase == "publishing" {
                operation.publishing().unwrap();
            }
            std::process::exit(0);
        }

        let temp = tempfile::tempdir().unwrap();
        for (phase, id, expected) in [
            (
                "prepared",
                "33333333333333333333333333333333",
                Status::Failed,
            ),
            (
                "publishing",
                "44444444444444444444444444444444",
                Status::Unknown,
            ),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "journal::tests::interrupted_process_preserves_phase_for_recovery",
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
                Journal::default().status(&directory, "alice", id).unwrap(),
                expected
            );
        }
    }
}

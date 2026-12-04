use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyList, PyModule};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use zarlib::operations::{
    self, AddInputOptions, CheckReport, CollisionPolicy, CommitInfo, CreateFilterOptions,
    CreateInputOptions, EncodingOptions, ExistingPolicy, ExtractedKind, ExtractionOptions,
    FilterSet, Progress,
};
use zarlib::{ContentAead, DeviceKind, EncryptionScope, MetadataType, Toc, TocEntry};

mod stream;

#[cfg(all(
    feature = "mimalloc",
    not(all(target_os = "linux", target_arch = "aarch64"))
))]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct WarningCollector {
    warnings: Mutex<Vec<String>>,
}

impl WarningCollector {
    fn new() -> Self {
        Self {
            warnings: Mutex::new(Vec::new()),
        }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.warnings.lock().expect("warning lock poisoned"))
    }
}

impl Progress for WarningCollector {
    fn message(&self, _message: &str) {}

    fn advance(&self, _amount: u64) {}

    fn warning(&self, message: &str) {
        self.warnings
            .lock()
            .expect("warning lock poisoned")
            .push(message.to_owned());
    }
}

fn runtime_error(error: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(error.to_string())
}

fn value_error(error: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn archive_string(path: PathBuf) -> PyResult<String> {
    path.into_os_string()
        .into_string()
        .map_err(|_| value_error("archive path is not valid UTF-8"))
}

fn encoding_options(block_size: usize, compression_level: i32) -> PyResult<EncodingOptions> {
    if block_size != 0 && !(64 * 1024..=32 * 1024 * 1024).contains(&block_size) {
        return Err(value_error(
            "block_size must be 0 (automatic) or between 64 KiB and 32 MiB",
        ));
    }
    if !(-7..=22).contains(&compression_level) {
        return Err(value_error("compression_level must be between -7 and 22"));
    }
    Ok(EncodingOptions {
        block_size,
        compression_level,
    })
}

fn filters(
    include_files: Option<Vec<String>>,
    exclude_files: Option<Vec<String>>,
    include_folders: Option<Vec<String>>,
    exclude_folders: Option<Vec<String>>,
) -> PyResult<FilterSet> {
    FilterSet::from_patterns(
        &include_files.unwrap_or_default(),
        &exclude_files.unwrap_or_default(),
        &include_folders.unwrap_or_default(),
        &exclude_folders.unwrap_or_default(),
        &[] as &[PathBuf],
    )
    .map_err(value_error)
}

fn collision_policy(policy: &str) -> PyResult<CollisionPolicy> {
    match policy {
        "error" => Ok(CollisionPolicy::Error),
        "latest" => Ok(CollisionPolicy::Latest),
        "first" => Ok(CollisionPolicy::First),
        "rename" => Ok(CollisionPolicy::Rename),
        "ask" => Ok(CollisionPolicy::Ask),
        _ => Err(value_error(
            "collision must be one of: error, latest, first, rename, ask",
        )),
    }
}

fn existing_policy(policy: &str) -> PyResult<ExistingPolicy> {
    match policy {
        "overwrite" => Ok(ExistingPolicy::Overwrite),
        "skip" => Ok(ExistingPolicy::Skip),
        "error" => Ok(ExistingPolicy::Error),
        "ask" => Ok(ExistingPolicy::Ask),
        _ => Err(value_error(
            "existing must be one of: overwrite, skip, error, ask",
        )),
    }
}

fn content_aead(algorithm: &str) -> PyResult<ContentAead> {
    match algorithm {
        "aes-256-gcm" => Ok(ContentAead::Aes256Gcm),
        "chacha20-poly1305" => Ok(ContentAead::ChaCha20Poly1305),
        _ => Err(value_error(
            "aead must be 'aes-256-gcm' or 'chacha20-poly1305'",
        )),
    }
}

fn parse_encryption_scope(scope: &str) -> PyResult<EncryptionScope> {
    match scope {
        "data" => Ok(EncryptionScope::Data),
        "header" => Ok(EncryptionScope::Header),
        "header-and-data" => Ok(EncryptionScope::HeaderAndData),
        _ => Err(value_error(
            "encryption_scope must be 'data', 'header', or 'header-and-data'",
        )),
    }
}

fn password_set(
    default: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<operations::PasswordSet> {
    let mut result = operations::PasswordSet::new(default);
    for (id, password) in passwords.unwrap_or_default() {
        let id =
            operations::parse_commit_id(&id).map_err(|error| value_error(error.to_string()))?;
        result.insert_for_commit(id, password);
    }
    Ok(result)
}

fn commit_id(id: &[u8; 4]) -> String {
    format!("{:08x}", u32::from_le_bytes(*id))
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    paths,
    *,
    strict = false,
    overwrite = false,
    save_metadata = false,
    save_modification_time = false,
    save_creation_time = false,
    save_access_time = false,
    include_special_files = false,
    verbose = false,
    block_size = 8388608,
    compression_level = 3,
    password = None,
    include_files = None,
    exclude_files = None,
    include_folders = None,
    exclude_folders = None,
    aead = "aes-256-gcm",
    encryption_scope = "header-and-data",
    commit_name = None,
    commit_description = None
))]
#[allow(clippy::too_many_arguments)]
fn create_archive<'py>(
    py: Python<'py>,
    archive: PathBuf,
    paths: Vec<PathBuf>,
    strict: bool,
    overwrite: bool,
    save_metadata: bool,
    save_modification_time: bool,
    save_creation_time: bool,
    save_access_time: bool,
    include_special_files: bool,
    verbose: bool,
    block_size: usize,
    compression_level: i32,
    password: Option<Vec<u8>>,
    include_files: Option<Vec<String>>,
    exclude_files: Option<Vec<String>>,
    include_folders: Option<Vec<String>>,
    exclude_folders: Option<Vec<String>>,
    aead: &str,
    encryption_scope: &str,
    commit_name: Option<String>,
    commit_description: Option<String>,
) -> PyResult<Bound<'py, PyDict>> {
    let archive = archive_string(archive)?;
    let options = encoding_options(block_size, compression_level)?;
    let filters = filters(
        include_files,
        exclude_files,
        include_folders,
        exclude_folders,
    )?;
    let aead = content_aead(aead)?;
    let encryption_scope = parse_encryption_scope(encryption_scope)?;
    let report = py
        .detach(move || {
            operations::create_archive_with_commit_details(
                &archive,
                &paths,
                strict,
                options,
                password
                    .as_deref()
                    .map(|password| (password, aead, encryption_scope)),
                None,
                CreateFilterOptions {
                    input: CreateInputOptions {
                        save_metadata,
                        save_modification_time,
                        save_creation_time,
                        save_access_time,
                        save_user: false,
                        include_special_files,
                        overwrite_existing: overwrite,
                        verbose,
                    },
                    filters: &filters,
                },
                operations::CommitDetails {
                    name: commit_name.as_deref(),
                    description: commit_description.as_deref(),
                },
            )
            .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let result = PyDict::new(py);
    result.set_item("block_size", report.block_size)?;
    result.set_item("warnings", report.warnings)?;
    result.set_item(
        "aead",
        match aead {
            ContentAead::Aes256Gcm => "aes-256-gcm",
            ContentAead::ChaCha20Poly1305 => "chacha20-poly1305",
        },
    )?;
    Ok(result)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    paths,
    *,
    strict = false,
    save_metadata = false,
    save_modification_time = false,
    save_creation_time = false,
    save_access_time = false,
    include_special_files = false,
    verbose = false,
    block_size = 8388608,
    compression_level = 3,
    include_files = None,
    exclude_files = None,
    include_folders = None,
    exclude_folders = None,
    password = None,
    aead = "aes-256-gcm",
    encryption_scope = "header-and-data",
    passwords = None,
    commit_name = None,
    commit_description = None
))]
#[allow(clippy::too_many_arguments)]
fn add_archive<'py>(
    py: Python<'py>,
    archive: PathBuf,
    paths: Vec<PathBuf>,
    strict: bool,
    save_metadata: bool,
    save_modification_time: bool,
    save_creation_time: bool,
    save_access_time: bool,
    include_special_files: bool,
    verbose: bool,
    block_size: usize,
    compression_level: i32,
    include_files: Option<Vec<String>>,
    exclude_files: Option<Vec<String>>,
    include_folders: Option<Vec<String>>,
    exclude_folders: Option<Vec<String>>,
    password: Option<Vec<u8>>,
    aead: &str,
    encryption_scope: &str,
    passwords: Option<HashMap<String, Vec<u8>>>,
    commit_name: Option<String>,
    commit_description: Option<String>,
) -> PyResult<Bound<'py, PyDict>> {
    let archive = archive_string(archive)?;
    let options = encoding_options(block_size, compression_level)?;
    let filters = filters(
        include_files,
        exclude_files,
        include_folders,
        exclude_folders,
    )?;
    let aead = content_aead(aead)?;
    let scope = parse_encryption_scope(encryption_scope)?;
    let passwords = password_set(password.clone(), passwords)?;
    let encryption = password.as_deref().map(|password| (password, aead, scope));
    let warnings = WarningCollector::new();
    py.detach(|| {
        operations::add_archive_with_commit_details(
            &archive,
            &paths,
            options,
            Some(&warnings),
            AddInputOptions {
                save_metadata,
                save_modification_time,
                save_creation_time,
                save_access_time,
                save_user: false,
                include_special_files,
                strict,
                verbose,
            },
            &filters,
            encryption,
            &passwords,
            operations::CommitDetails {
                name: commit_name.as_deref(),
                description: commit_description.as_deref(),
            },
        )
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)?;
    let result = PyDict::new(py);
    result.set_item("warnings", warnings.take())?;
    Ok(result)
}

#[pyfunction]
#[pyo3(signature = (archive, commit, *, name = None, description = None, remove_name = false, remove_description = false, password = None, passwords = None))]
#[allow(clippy::too_many_arguments)]
fn update_commit_details(
    py: Python<'_>,
    archive: PathBuf,
    commit: String,
    name: Option<String>,
    description: Option<String>,
    remove_name: bool,
    remove_description: bool,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<()> {
    if (remove_name && name.is_some()) || (remove_description && description.is_some()) {
        return Err(value_error(
            "cannot set and remove the same field".to_owned(),
        ));
    }
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let name = if remove_name {
        operations::CommitField::Remove
    } else {
        name.as_deref().map_or(
            operations::CommitField::Unchanged,
            operations::CommitField::Set,
        )
    };
    let description = if remove_description {
        operations::CommitField::Remove
    } else {
        description.as_deref().map_or(
            operations::CommitField::Unchanged,
            operations::CommitField::Set,
        )
    };
    py.detach(|| {
        operations::update_commit_details(
            &archive,
            &commit,
            operations::CommitDetailsUpdate { name, description },
            &passwords,
        )
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)
}

#[pyfunction]
fn remove_archive(py: Python<'_>, archive: PathBuf, paths: Vec<PathBuf>) -> PyResult<()> {
    let archive = archive_string(archive)?;
    py.detach(|| operations::remove_archive(&archive, &paths).map_err(|e| e.to_string()))
        .map_err(runtime_error)
}

#[pyfunction]
fn undo_archive(py: Python<'_>, archive: PathBuf, commits: usize) -> PyResult<()> {
    let archive = archive_string(archive)?;
    py.detach(|| operations::remove_commits(&archive, commits).map_err(|error| error.to_string()))
        .map_err(runtime_error)
}

#[pyfunction]
#[pyo3(signature = (archive, commits, *, output = None, password = None, passwords = None))]
fn remove_archive_commits(
    py: Python<'_>,
    archive: PathBuf,
    commits: Vec<String>,
    output: Option<PathBuf>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<bool> {
    let archive = archive_string(archive)?;
    let output = output.map(archive_string).transpose()?;
    let passwords = password_set(password, passwords)?;
    py.detach(|| {
        operations::remove_archive_commits_with_passwords(
            &archive,
            &commits,
            output.as_deref(),
            &passwords,
        )
        .map(|result| result.replay_validated)
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    from_id,
    to_id,
    *,
    block_size = 8388608,
    compression_level = 3
))]
fn join_archive(
    py: Python<'_>,
    archive: PathBuf,
    from_id: String,
    to_id: String,
    block_size: usize,
    compression_level: i32,
) -> PyResult<Bound<'_, PyDict>> {
    let archive = archive_string(archive)?;
    let options = encoding_options(block_size, compression_level)?;
    let warnings = WarningCollector::new();
    py.detach(|| {
        operations::join_archive_with_encoding_progress(
            &archive,
            &from_id,
            &to_id,
            options,
            Some(&warnings),
        )
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)?;
    let result = PyDict::new(py);
    result.set_item("warnings", warnings.take())?;
    Ok(result)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    from_id,
    to_id,
    new_password,
    *,
    output = None,
    aead = "aes-256-gcm",
    encryption_scope = "header-and-data",
    password = None,
    passwords = None,
    strict = false
))]
#[allow(clippy::too_many_arguments)]
fn encrypt_archive_commits(
    py: Python<'_>,
    archive: PathBuf,
    from_id: String,
    to_id: String,
    new_password: Vec<u8>,
    output: Option<PathBuf>,
    aead: &str,
    encryption_scope: &str,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
    strict: bool,
) -> PyResult<()> {
    let archive = archive_string(archive)?;
    let output = output.map(archive_string).transpose()?;
    let aead = content_aead(aead)?;
    let scope = parse_encryption_scope(encryption_scope)?;
    let passwords = password_set(password, passwords)?;
    py.detach(move || {
        operations::encrypt_archive_commits(
            &archive,
            operations::CommitRangeOptions {
                from_id: &from_id,
                to_id: &to_id,
                output: output.as_deref(),
                passwords: &passwords,
                strict,
            },
            &new_password,
            aead,
            scope,
        )
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    from_id,
    to_id,
    *,
    output = None,
    password = None,
    passwords = None,
    strict = false
))]
#[allow(clippy::too_many_arguments)]
fn decrypt_archive_commits(
    py: Python<'_>,
    archive: PathBuf,
    from_id: String,
    to_id: String,
    output: Option<PathBuf>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
    strict: bool,
) -> PyResult<()> {
    let archive = archive_string(archive)?;
    let output = output.map(archive_string).transpose()?;
    let passwords = password_set(password, passwords)?;
    py.detach(move || {
        operations::decrypt_archive_commits(
            &archive,
            operations::CommitRangeOptions {
                from_id: &from_id,
                to_id: &to_id,
                output: output.as_deref(),
                passwords: &passwords,
                strict,
            },
        )
        .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)
}

#[pyfunction]
#[pyo3(signature = (archive, *, recover = false, password = None, passwords = None))]
fn check_archive(
    py: Python<'_>,
    archive: PathBuf,
    recover: bool,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'_, PyDict>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let report = py
        .detach(|| {
            operations::check_archive_with_recovery_and_passwords(&archive, recover, &passwords)
                .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    check_report_dict(py, report)
}

#[pyfunction]
#[pyo3(signature = (archive, *, verbose = false, password = None, passwords = None))]
fn info_archive(
    py: Python<'_>,
    archive: PathBuf,
    verbose: bool,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'_, PyList>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let commits = py
        .detach(|| {
            operations::info_archive_with_passwords(&archive, verbose, &passwords)
                .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let output = PyList::empty(py);
    for commit in commits {
        output.append(commit_info_dict(py, commit)?)?;
    }
    Ok(output)
}

#[pyfunction]
#[pyo3(signature = (archive, *, password = None, passwords = None))]
fn cross_commit_references(
    py: Python<'_>,
    archive: PathBuf,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'_, PyList>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let references = py
        .detach(|| {
            operations::cross_commit_references_with_passwords(&archive, &passwords)
                .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let output = PyList::empty(py);
    for reference in references {
        let item = PyDict::new(py);
        item.set_item(
            "referencing_commit",
            format!("{:08x}", u32::from_le_bytes(reference.referencing_commit)),
        )?;
        item.set_item(
            "source_commit",
            format!("{:08x}", u32::from_le_bytes(reference.source_commit)),
        )?;
        item.set_item("path", reference.path.as_str())?;
        output.append(item)?;
    }
    Ok(output)
}

#[pyfunction]
#[pyo3(signature = (archive, *, from_commit = None, to = None, commit_names = None, password = None, passwords = None))]
fn list_archive(
    py: Python<'_>,
    archive: PathBuf,
    from_commit: Option<String>,
    to: Option<String>,
    commit_names: Option<Vec<String>>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'_, PyList>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let names = commit_names.unwrap_or_default();
    let toc = py
        .detach(|| {
            operations::list_archive_with_selection(
                &archive,
                operations::CommitSelection {
                    from: from_commit.as_deref(),
                    to: to.as_deref(),
                    names: &names,
                },
                &passwords,
            )
            .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    toc_dicts(py, toc)
}

#[pyfunction]
#[pyo3(signature = (archive, start, end, *, password = None, passwords = None))]
fn diff_archive<'py>(
    py: Python<'py>,
    archive: PathBuf,
    start: String,
    end: String,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'py, PyDict>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let result = py
        .detach(|| {
            operations::diff_archive_with_passwords(&archive, &start, &end, &passwords)
                .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let output = PyDict::new(py);
    for (name, entries) in [
        ("added", result.added),
        ("removed", result.removed),
        ("changed", result.changed),
    ] {
        let category = PyDict::new(py);
        for (path, entry) in entries {
            let sizes = PyDict::new(py);
            sizes.set_item("old_size", entry.old_size)?;
            sizes.set_item("new_size", entry.new_size)?;
            category.set_item(path.as_str(), sizes)?;
        }
        output.set_item(name, category)?;
    }
    Ok(output)
}

#[pyfunction]
#[pyo3(signature = (archive, file_filter, pattern, *, before = 0, after = 0, to = None, password = None, passwords = None))]
#[allow(clippy::too_many_arguments)]
fn grep_archive<'py>(
    py: Python<'py>,
    archive: PathBuf,
    file_filter: String,
    pattern: String,
    before: usize,
    after: usize,
    to: Option<String>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<Bound<'py, PyList>> {
    let archive = archive_string(archive)?;
    let passwords = password_set(password, passwords)?;
    let results = py
        .detach(|| {
            operations::grep_archive(
                &archive,
                &file_filter,
                &pattern,
                operations::GrepOptions {
                    before,
                    after,
                    to: to.as_deref(),
                    passwords: Some(&passwords),
                },
            )
            .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let output = PyList::empty(py);
    for file in results {
        let item = PyDict::new(py);
        item.set_item("path", file.path.as_str())?;
        let lines = PyList::empty(py);
        for line in file.lines {
            let record = PyDict::new(py);
            record.set_item("line_number", line.line_number)?;
            record.set_item("bytes", PyBytes::new(py, &line.bytes))?;
            record.set_item("is_match", line.is_match)?;
            lines.append(record)?;
        }
        item.set_item("lines", lines)?;
        output.append(item)?;
    }
    Ok(output)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    destination,
    *,
    dry_run = false,
    from_commit = None,
    to = None,
    commit_names = None,
    password = None,
    passwords = None,
    collision = "rename",
    existing = "error",
    restore_metadata = false,
    restore_symlinks = false,
    restore_devices = false,
    include_files = None,
    exclude_files = None,
    include_folders = None,
    exclude_folders = None
))]
#[allow(clippy::too_many_arguments)]
fn extract_archive<'py>(
    py: Python<'py>,
    archive: PathBuf,
    destination: PathBuf,
    dry_run: bool,
    from_commit: Option<String>,
    to: Option<String>,
    commit_names: Option<Vec<String>>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
    collision: &str,
    existing: &str,
    restore_metadata: bool,
    restore_symlinks: bool,
    restore_devices: bool,
    include_files: Option<Vec<String>>,
    exclude_files: Option<Vec<String>>,
    include_folders: Option<Vec<String>>,
    exclude_folders: Option<Vec<String>>,
) -> PyResult<Bound<'py, PyDict>> {
    let archive = archive_string(archive)?;
    let collision_policy = collision_policy(collision)?;
    let existing_policy = existing_policy(existing)?;
    let filters = filters(
        include_files,
        exclude_files,
        include_folders,
        exclude_folders,
    )?;
    let passwords = password_set(password, passwords)?;
    let names = commit_names.unwrap_or_default();
    let plan = py
        .detach(|| {
            let options = ExtractionOptions {
                dry_run,
                to: to.as_deref(),
                collision_policy,
                existing_policy,
                restore_metadata,
                restore_symlinks,
                restore_devices,
                strip_top_level: false,
            };
            if from_commit.is_some() || !names.is_empty() {
                operations::extract_archive_with_selection(
                    &archive,
                    &destination,
                    options,
                    operations::CommitSelection {
                        from: from_commit.as_deref(),
                        to: to.as_deref(),
                        names: &names,
                    },
                    &passwords,
                    None,
                    &filters,
                    Default::default(),
                )
            } else {
                operations::extract_archive_with_passwords_progress_and_filters(
                    &archive,
                    &destination,
                    options,
                    &passwords,
                    None,
                    &filters,
                )
            }
            .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let result = PyDict::new(py);
    result.set_item(
        "directories",
        plan.directories
            .iter()
            .map(|path| display_path(path))
            .collect::<Vec<_>>(),
    )?;
    let files = PyList::empty(py);
    for (path, entry, kind) in plan.files {
        let file = PyDict::new(py);
        file.set_item("path", display_path(&path))?;
        file.set_item("size", entry.size)?;
        file.set_item("block_indices", entry.block_indices)?;
        match kind {
            ExtractedKind::File => file.set_item("type", "file")?,
            ExtractedKind::Symlink(target) => {
                file.set_item("type", "symlink")?;
                file.set_item("target", target)?;
            }
            ExtractedKind::NamedPipe => file.set_item("type", "named_pipe")?,
            ExtractedKind::Device { kind, major, minor } => {
                file.set_item("type", "device")?;
                file.set_item(
                    "device_kind",
                    match kind {
                        DeviceKind::Character => "character",
                        DeviceKind::Block => "block",
                    },
                )?;
                file.set_item("major", major)?;
                file.set_item("minor", minor)?;
            }
        }
        files.append(file)?;
    }
    result.set_item("files", files)?;
    result.set_item("dry_run", dry_run)?;
    Ok(result)
}

#[pyfunction]
#[pyo3(signature = (
    archive,
    *,
    from_commit = None,
    to = None,
    commit_names = None,
    password = None,
    passwords = None,
    size_limit = None,
    offset = 0,
    include_files = None,
    exclude_files = None,
    include_folders = None,
    exclude_folders = None
))]
#[allow(clippy::too_many_arguments)]
fn extract_archive_to_memory(
    py: Python<'_>,
    archive: PathBuf,
    from_commit: Option<String>,
    to: Option<String>,
    commit_names: Option<Vec<String>>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
    size_limit: Option<u64>,
    offset: u64,
    include_files: Option<Vec<String>>,
    exclude_files: Option<Vec<String>>,
    include_folders: Option<Vec<String>>,
    exclude_folders: Option<Vec<String>>,
) -> PyResult<Bound<'_, PyDict>> {
    let archive = archive_string(archive)?;
    let filters = filters(
        include_files,
        exclude_files,
        include_folders,
        exclude_folders,
    )?;
    let passwords = password_set(password, passwords)?;
    let names = commit_names.unwrap_or_default();
    let files = py
        .detach(|| {
            operations::extract_archive_to_memory_with_selection(
                &archive,
                operations::CommitSelection {
                    from: from_commit.as_deref(),
                    to: to.as_deref(),
                    names: &names,
                },
                &passwords,
                size_limit,
                offset,
                &filters,
            )
            .map_err(|error| error.to_string())
        })
        .map_err(runtime_error)?;
    let result = PyDict::new(py);
    for (path, contents) in files {
        result.set_item(path, PyBytes::new(py, &contents))?;
    }
    Ok(result)
}

#[pyfunction]
fn read_custom_metadata(py: Python<'_>, archive: PathBuf) -> PyResult<Bound<'_, PyDict>> {
    let archive = archive_string(archive)?;
    let metadata = py
        .detach(|| operations::read_custom_metadata(&archive).map_err(|error| error.to_string()))
        .map_err(runtime_error)?;
    let result = PyDict::new(py);
    for (key, value) in metadata {
        match value {
            MetadataType::String(value) => result.set_item(key, value)?,
            MetadataType::I64(value) => result.set_item(key, value)?,
            MetadataType::F64(value) => result.set_item(key, value)?,
        }
    }
    Ok(result)
}

fn custom_metadata_value(value: &Bound<'_, PyAny>) -> PyResult<MetadataType> {
    if value.is_instance_of::<PyBool>() {
        return Err(value_error("metadata values cannot be booleans"));
    }
    if value.is_instance_of::<PyFloat>() {
        let value = value.extract::<f64>()?;
        if !value.is_finite() {
            return Err(value_error("metadata float values must be finite"));
        }
        return Ok(MetadataType::F64(value));
    }
    if let Ok(value) = value.extract::<i64>() {
        return Ok(MetadataType::I64(value));
    }
    if let Ok(value) = value.extract::<String>() {
        return Ok(MetadataType::String(value));
    }
    Err(value_error(
        "metadata values must be strings, signed integers, or finite floats",
    ))
}

#[pyfunction]
#[pyo3(signature = (archive, *, set = None, remove = None))]
fn update_custom_metadata<'py>(
    py: Python<'py>,
    archive: PathBuf,
    set: Option<Bound<'py, PyDict>>,
    remove: Option<Vec<String>>,
) -> PyResult<()> {
    let archive = archive_string(archive)?;
    let mut values = Vec::new();
    if let Some(set) = set {
        for (key, value) in set.iter() {
            let key = key.extract::<String>()?;
            values.push((key, custom_metadata_value(&value)?));
        }
    }
    let remove = remove.unwrap_or_default();
    py.detach(move || {
        operations::update_custom_metadata(&archive, &values, &remove)
            .map_err(|error| error.to_string())
    })
    .map_err(runtime_error)
}

fn display_path(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

fn check_report_dict(py: Python<'_>, report: CheckReport) -> PyResult<Bound<'_, PyDict>> {
    let result = PyDict::new(py);
    result.set_item("commits", report.commits)?;
    result.set_item("checked_blocks", report.checked_blocks)?;
    result.set_item("encrypted_blocks", report.encrypted_blocks)?;
    result.set_item("recoveries", report.recoveries)?;
    result.set_item("logical_state_readable", report.logical_state_readable)?;
    result.set_item("recovery_messages", report.recovery_messages)?;
    Ok(result)
}

fn commit_info_dict(py: Python<'_>, commit: CommitInfo) -> PyResult<Bound<'_, PyDict>> {
    let result = PyDict::new(py);
    result.set_item("id", commit_id(&commit.id))?;
    result.set_item("size", commit.size)?;
    result.set_item("header_size", commit.header_size)?;
    result.set_item("data_size", commit.data_size)?;
    result.set_item("name", &commit.name)?;
    result.set_item("description", &commit.description)?;
    result.set_item(
        "cross_commit_reference_count",
        commit.cross_commit_references.as_ref().map(Vec::len),
    )?;
    result.set_item("uncompressed_size", commit.uncompressed_size)?;
    result.set_item("ratio_percent", commit.ratio_percent)?;
    result.set_item("header_encrypted", commit.header_encrypted)?;
    result.set_item("data_encrypted", commit.data_encrypted)?;
    result.set_item(
        "encryption_algorithm",
        commit
            .encryption_algorithm
            .map(|algorithm| match algorithm {
                ContentAead::Aes256Gcm => "aes-256-gcm",
                ContentAead::ChaCha20Poly1305 => "chacha20-poly1305",
            }),
    )?;
    if let Some(header) = commit.header_compression {
        let header_dict = PyDict::new(py);
        header_dict.set_item("compressed_size", header.compressed_size)?;
        header_dict.set_item("uncompressed_size", header.uncompressed_size)?;
        header_dict.set_item("ratio_percent", header.ratio_percent)?;
        result.set_item("header_compression", header_dict)?;
    } else {
        result.set_item("header_compression", py.None())?;
    }
    if let Some(details) = commit.details {
        let details_dict = PyDict::new(py);
        let groups = PyDict::new(py);
        for (name, group) in details.groups {
            let group_dict = PyDict::new(py);
            group_dict.set_item("files", group.files)?;
            group_dict.set_item("compressed_size", group.compressed_size)?;
            group_dict.set_item("uncompressed_size", group.uncompressed_size)?;
            group_dict.set_item("has_encrypted_blocks", group.has_encrypted_blocks)?;
            groups.set_item(name, group_dict)?;
        }
        details_dict.set_item("groups", groups)?;
        details_dict.set_item("deduplicated_files", details.deduplicated_files)?;
        details_dict.set_item(
            "deduplicated_uncompressed_size",
            details.deduplicated_uncompressed_size,
        )?;
        details_dict.set_item("symlinks", details.symlinks)?;
        details_dict.set_item("named_pipes", details.named_pipes)?;
        details_dict.set_item("devices", details.devices)?;
        result.set_item("details", details_dict)?;
    } else {
        result.set_item("details", py.None())?;
    }
    Ok(result)
}

fn toc_dicts(py: Python<'_>, toc: Toc) -> PyResult<Bound<'_, PyList>> {
    let output = PyList::empty(py);
    for (path, entry) in toc.iter() {
        let record = PyDict::new(py);
        record.set_item("path", path.as_str())?;
        match entry {
            TocEntry::File(file) => {
                record.set_item("type", "file")?;
                record.set_item("size", file.size)?;
                record.set_item("block_indices", file.block_indices.clone())?;
                record.set_item("checksum", file.checksum)?;
            }
            TocEntry::Directory => record.set_item("type", "directory")?,
            TocEntry::Symlink { target } => {
                record.set_item("type", "symlink")?;
                record.set_item("target", target)?;
            }
            TocEntry::NamedPipe => record.set_item("type", "named_pipe")?,
            TocEntry::Device { kind, major, minor } => {
                record.set_item("type", "device")?;
                record.set_item(
                    "device_kind",
                    match kind {
                        DeviceKind::Character => "character",
                        DeviceKind::Block => "block",
                    },
                )?;
                record.set_item("major", major)?;
                record.set_item("minor", minor)?;
            }
        }
        output.append(record)?;
    }
    Ok(output)
}

#[pymodule(gil_used = false)]
fn _pyzarlib(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<stream::PythonCompressedStream>()?;
    module.add_function(wrap_pyfunction!(create_archive, module)?)?;
    module.add_function(wrap_pyfunction!(
        stream::create_archive_from_streams,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(stream::extract_file_to_stream, module)?)?;
    module.add_function(wrap_pyfunction!(add_archive, module)?)?;
    module.add_function(wrap_pyfunction!(remove_archive, module)?)?;
    module.add_function(wrap_pyfunction!(undo_archive, module)?)?;
    module.add_function(wrap_pyfunction!(remove_archive_commits, module)?)?;
    module.add_function(wrap_pyfunction!(join_archive, module)?)?;
    module.add_function(wrap_pyfunction!(encrypt_archive_commits, module)?)?;
    module.add_function(wrap_pyfunction!(decrypt_archive_commits, module)?)?;
    module.add_function(wrap_pyfunction!(check_archive, module)?)?;
    module.add_function(wrap_pyfunction!(info_archive, module)?)?;
    module.add_function(wrap_pyfunction!(cross_commit_references, module)?)?;
    module.add_function(wrap_pyfunction!(list_archive, module)?)?;
    module.add_function(wrap_pyfunction!(grep_archive, module)?)?;
    module.add_function(wrap_pyfunction!(diff_archive, module)?)?;
    module.add_function(wrap_pyfunction!(extract_archive, module)?)?;
    module.add_function(wrap_pyfunction!(extract_archive_to_memory, module)?)?;
    module.add_function(wrap_pyfunction!(read_custom_metadata, module)?)?;
    module.add_function(wrap_pyfunction!(update_custom_metadata, module)?)?;
    module.add_function(wrap_pyfunction!(update_commit_details, module)?)?;
    Ok(())
}

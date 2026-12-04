use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;
use zarlib::operations::{
    self, AddInputOptions, CollisionPolicy, CreateFilterOptions, CreateInputOptions,
    EncodingOptions, ExistingPolicy, ExtractionOptions, FilterSet, Progress,
};
use zarlib::{ContentAead, EncryptionScope, MetadataType};

mod stream;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct WarningCollector(Mutex<Vec<String>>);

impl WarningCollector {
    fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().expect("warning lock poisoned"))
    }
}

impl Progress for WarningCollector {
    fn message(&self, _message: &str) {}

    fn advance(&self, _amount: u64) {}

    fn warning(&self, message: &str) {
        self.0
            .lock()
            .expect("warning lock poisoned")
            .push(message.to_owned());
    }
}

fn required_string<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("'{key}' must be a string"))
}

fn optional_string<'a>(request: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match request.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        _ => Err(format!("'{key}' must be a string or null")),
    }
}

fn bool_option(request: &Value, key: &str, default: bool) -> Result<bool, String> {
    request.get(key).map_or(Ok(default), |value| {
        value
            .as_bool()
            .ok_or_else(|| format!("'{key}' must be a boolean"))
    })
}

fn integer_option<T>(request: &Value, key: &str, default: T) -> Result<T, String>
where
    T: TryFrom<u64> + Copy,
{
    match request.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_u64()
            .and_then(|number| T::try_from(number).ok())
            .ok_or_else(|| format!("'{key}' must be a non-negative integer in range")),
    }
}

fn paths(request: &Value) -> Result<Vec<PathBuf>, String> {
    request
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(|| "'paths' must be an array of strings".to_owned())?
        .iter()
        .map(|path| {
            path.as_str()
                .map(PathBuf::from)
                .ok_or_else(|| "'paths' must contain only strings".to_owned())
        })
        .collect()
}

fn string_list(request: &Value, key: &str) -> Result<Vec<String>, String> {
    match request.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("'{key}' must contain only strings"))
            })
            .collect(),
        _ => Err(format!("'{key}' must be an array of strings")),
    }
}

fn filters(request: &Value) -> Result<FilterSet, String> {
    let include_files = string_list(request, "include_files")?;
    let exclude_files = string_list(request, "exclude_files")?;
    let include_folders = string_list(request, "include_folders")?;
    let exclude_folders = string_list(request, "exclude_folders")?;
    FilterSet::from_patterns(
        &include_files,
        &exclude_files,
        &include_folders,
        &exclude_folders,
        &[] as &[PathBuf],
    )
    .map_err(|error| error.to_string())
}

fn encoding_options(request: &Value) -> Result<EncodingOptions, String> {
    let block_size = integer_option(request, "block_size", 8 * 1024 * 1024_usize)?;
    if block_size != 0 && !(64 * 1024..=32 * 1024 * 1024).contains(&block_size) {
        return Err("'block_size' must be 0 (automatic) or between 64 KiB and 32 MiB".to_owned());
    }
    let compression_level = request
        .get("compression_level")
        .map_or(Ok(3_i32), |value| {
            value
                .as_i64()
                .and_then(|level| i32::try_from(level).ok())
                .ok_or_else(|| "'compression_level' must be an integer".to_owned())
        })?;
    if !(-7..=22).contains(&compression_level) {
        return Err("'compression_level' must be between -7 and 22".to_owned());
    }
    Ok(EncodingOptions {
        block_size,
        compression_level,
    })
}

fn password(request: &Value) -> Result<Option<Vec<u8>>, String> {
    optional_string(request, "password")
        .map(|password| password.map(|value| value.as_bytes().to_vec()))
}

fn passwords(request: &Value) -> Result<operations::PasswordSet, String> {
    let mut default = password(request)?;
    let mut entries_by_commit = Vec::new();
    if let Some(entries) = request.get("passwords") {
        let entries = entries
            .as_object()
            .ok_or("'passwords' must be an object keyed by commit ID")?;
        for (commit_id, value) in entries {
            let value = value
                .as_str()
                .ok_or("password values must be strings")?
                .as_bytes()
                .to_vec();
            if commit_id == "default" {
                if default.is_some() {
                    return Err("specify the default password only once".to_owned());
                }
                default = Some(value);
            } else {
                let id =
                    operations::parse_commit_id(commit_id).map_err(|error| error.to_string())?;
                entries_by_commit.push((id, value));
            }
        }
    }
    let mut result = operations::PasswordSet::new(default);
    for (id, value) in entries_by_commit {
        result.insert_for_commit(id, value);
    }
    Ok(result)
}

fn content_aead(request: &Value) -> Result<ContentAead, String> {
    match request
        .get("aead")
        .and_then(Value::as_str)
        .unwrap_or("aes-256-gcm")
    {
        "aes-256-gcm" => Ok(ContentAead::Aes256Gcm),
        "chacha20-poly1305" => Ok(ContentAead::ChaCha20Poly1305),
        _ => Err("'aead' must be 'aes-256-gcm' or 'chacha20-poly1305'".to_owned()),
    }
}

fn encryption_scope(request: &Value) -> Result<EncryptionScope, String> {
    match request
        .get("encryption_scope")
        .and_then(Value::as_str)
        .unwrap_or("header-and-data")
    {
        "data" => Ok(EncryptionScope::Data),
        "header" => Ok(EncryptionScope::Header),
        "header-and-data" => Ok(EncryptionScope::HeaderAndData),
        _ => Err("'encryption_scope' must be 'data', 'header', or 'header-and-data'".to_owned()),
    }
}

fn create(request: &Value) -> Result<Value, String> {
    if request.get("save_dates").is_some() {
        return Err("'save_dates' was renamed to 'save_modification_time'".to_owned());
    }
    let archive = required_string(request, "archive")?;
    let input_paths = paths(request)?;
    let options = encoding_options(request)?;
    let filters = filters(request)?;
    let aead = content_aead(request)?;
    let scope = encryption_scope(request)?;
    let report = operations::create_archive_with_commit_details(
        archive,
        &input_paths,
        bool_option(request, "strict", false)?,
        options,
        password(request)?
            .as_deref()
            .map(|password| (password, aead, scope)),
        None,
        CreateFilterOptions {
            input: CreateInputOptions {
                save_metadata: bool_option(request, "save_metadata", false)?,
                save_modification_time: bool_option(request, "save_modification_time", false)?,
                save_creation_time: bool_option(request, "save_creation_time", false)?,
                save_access_time: bool_option(request, "save_access_time", false)?,
                save_user: bool_option(request, "save_user", false)?,
                include_special_files: bool_option(request, "include_special_files", false)?,
                overwrite_existing: bool_option(request, "overwrite", false)?,
                verbose: bool_option(request, "verbose", false)?,
            },
            filters: &filters,
        },
        operations::CommitDetails {
            name: optional_string(request, "commit_name")?,
            description: optional_string(request, "commit_description")?,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(json!({
        "block_size": report.block_size,
        "warnings": report.warnings,
        "aead": match aead {
            ContentAead::Aes256Gcm => "aes-256-gcm",
            ContentAead::ChaCha20Poly1305 => "chacha20-poly1305",
        },
    }))
}

fn add(request: &Value) -> Result<Value, String> {
    if request.get("save_dates").is_some() {
        return Err("'save_dates' was renamed to 'save_modification_time'".to_owned());
    }
    let archive = required_string(request, "archive")?;
    let input_paths = paths(request)?;
    let options = encoding_options(request)?;
    let filters = filters(request)?;
    let warnings = WarningCollector::new();
    let password = password(request)?;
    let aead = content_aead(request)?;
    let scope = encryption_scope(request)?;
    let passwords = passwords(request)?;
    operations::add_archive_with_commit_details(
        archive,
        &input_paths,
        options,
        Some(&warnings),
        AddInputOptions {
            save_metadata: bool_option(request, "save_metadata", false)?,
            save_modification_time: bool_option(request, "save_modification_time", false)?,
            save_creation_time: bool_option(request, "save_creation_time", false)?,
            save_access_time: bool_option(request, "save_access_time", false)?,
            save_user: bool_option(request, "save_user", false)?,
            include_special_files: bool_option(request, "include_special_files", false)?,
            strict: bool_option(request, "strict", false)?,
            verbose: bool_option(request, "verbose", false)?,
        },
        &filters,
        password.as_deref().map(|password| (password, aead, scope)),
        &passwords,
        operations::CommitDetails {
            name: optional_string(request, "commit_name")?,
            description: optional_string(request, "commit_description")?,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(json!({ "warnings": warnings.take() }))
}

fn update_commit_details(request: &Value) -> Result<Value, String> {
    let field = |key| match request.get(key) {
        None => Ok(operations::CommitField::Unchanged),
        Some(Value::Null) => Ok(operations::CommitField::Remove),
        Some(Value::String(value)) => Ok(operations::CommitField::Set(value)),
        _ => Err(format!("'{key}' must be a string or null")),
    };
    operations::update_commit_details(
        required_string(request, "archive")?,
        required_string(request, "commit")?,
        operations::CommitDetailsUpdate {
            name: field("name")?,
            description: field("description")?,
        },
        &passwords(request)?,
    )
    .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn remove(request: &Value) -> Result<Value, String> {
    operations::remove_archive(required_string(request, "archive")?, &paths(request)?)
        .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn custom_metadata_value(value: &Value) -> Result<MetadataType, String> {
    match value {
        Value::String(value) => Ok(MetadataType::String(value.clone())),
        Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                Ok(MetadataType::I64(value))
            } else if number.is_u64() {
                Err("metadata integer values must fit in a signed 64-bit integer".to_owned())
            } else if let Some(value) = number.as_f64().filter(|value| value.is_finite()) {
                Ok(MetadataType::F64(value))
            } else {
                Err("metadata numeric values must be finite".to_owned())
            }
        }
        _ => Err("metadata values must be strings, integers, or finite numbers".to_owned()),
    }
}

fn read_custom_metadata(request: &Value) -> Result<Value, String> {
    let metadata = operations::read_custom_metadata(required_string(request, "archive")?)
        .map_err(|error| error.to_string())?;
    let values = metadata
        .into_iter()
        .map(|(key, value)| {
            let value = match value {
                MetadataType::String(value) => json!(value),
                MetadataType::I64(value) => json!(value),
                MetadataType::F64(value) => json!(value),
            };
            (key, value)
        })
        .collect::<Map<_, _>>();
    Ok(Value::Object(values))
}

fn update_custom_metadata(request: &Value) -> Result<Value, String> {
    let set = match request.get("set") {
        None => Vec::new(),
        Some(Value::Object(values)) => values
            .iter()
            .map(|(key, value)| Ok((key.clone(), custom_metadata_value(value)?)))
            .collect::<Result<Vec<_>, String>>()?,
        Some(_) => return Err("'set' must be an object of metadata values".to_owned()),
    };
    operations::update_custom_metadata(
        required_string(request, "archive")?,
        &set,
        &string_list(request, "remove")?,
    )
    .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn join(request: &Value) -> Result<Value, String> {
    let warnings = WarningCollector::new();
    operations::join_archive_with_encoding_progress(
        required_string(request, "archive")?,
        required_string(request, "from_id")?,
        required_string(request, "to_id")?,
        encoding_options(request)?,
        Some(&warnings),
    )
    .map_err(|error| error.to_string())?;
    Ok(json!({ "warnings": warnings.take() }))
}

fn undo(request: &Value) -> Result<Value, String> {
    let commits = request
        .get("commits")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or("'commits' must be a positive integer in range")?;
    operations::remove_commits(required_string(request, "archive")?, commits)
        .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn remove_archive_commits(request: &Value) -> Result<Value, String> {
    let result = operations::remove_archive_commits_with_passwords(
        required_string(request, "archive")?,
        &string_list(request, "commits")?,
        optional_string(request, "output")?,
        &passwords(request)?,
    )
    .map_err(|error| error.to_string())?;
    Ok(json!({ "replay_validated": result.replay_validated }))
}

fn encrypt_commits(request: &Value) -> Result<Value, String> {
    let archive = required_string(request, "archive")?;
    let from_id = required_string(request, "from_id")?;
    let to_id = required_string(request, "to_id")?;
    let output = optional_string(request, "output")?;
    let new_password = required_string(request, "new_password")?.as_bytes();
    let algorithm = content_aead(request)?;
    let scope = encryption_scope(request)?;
    let passwords = passwords(request)?;
    operations::encrypt_archive_commits(
        archive,
        operations::CommitRangeOptions {
            from_id,
            to_id,
            output,
            passwords: &passwords,
            strict: bool_option(request, "strict", false)?,
        },
        new_password,
        algorithm,
        scope,
    )
    .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn decrypt_commits(request: &Value) -> Result<Value, String> {
    let archive = required_string(request, "archive")?;
    let passwords = passwords(request)?;
    operations::decrypt_archive_commits(
        archive,
        operations::CommitRangeOptions {
            from_id: required_string(request, "from_id")?,
            to_id: required_string(request, "to_id")?,
            output: optional_string(request, "output")?,
            passwords: &passwords,
            strict: bool_option(request, "strict", false)?,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

fn check(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let report = operations::check_archive_with_recovery_and_passwords(
        required_string(request, "archive")?,
        bool_option(request, "recover", false)?,
        &passwords,
    )
    .map_err(|error| error.to_string())?;
    Ok(json!({
        "commits": report.commits,
        "checked_blocks": report.checked_blocks,
        "encrypted_blocks": report.encrypted_blocks,
        "recoveries": report.recoveries,
        "logical_state_readable": report.logical_state_readable,
        "recovery_messages": report.recovery_messages,
    }))
}

fn info(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let commits = operations::info_archive_with_passwords(
        required_string(request, "archive")?,
        bool_option(request, "verbose", false)?,
        &passwords,
    )
    .map_err(|error| error.to_string())?;
    let result = commits
        .into_iter()
        .map(|commit| {
            let details = commit.details.map(|details| {
                let groups = details
                    .groups
                    .into_iter()
                    .map(|(name, group)| {
                        (
                            name.to_owned(),
                            json!({
                                "files": group.files,
                                "compressed_size": group.compressed_size,
                                "uncompressed_size": group.uncompressed_size,
                                "has_encrypted_blocks": group.has_encrypted_blocks,
                            }),
                        )
                    })
                    .collect::<Map<_, _>>();
                json!({
                    "groups": groups,
                    "deduplicated_files": details.deduplicated_files,
                    "deduplicated_uncompressed_size": details.deduplicated_uncompressed_size,
                    "symlinks": details.symlinks,
                    "named_pipes": details.named_pipes,
                    "devices": details.devices,
                    "entry_metadata": {
                        "owner": details.entry_metadata.owner,
                        "group": details.entry_metadata.group,
                        "permissions": details.entry_metadata.permissions,
                        "modification_times": details.entry_metadata.modification_times,
                        "creation_times": details.entry_metadata.creation_times,
                        "access_times": details.entry_metadata.access_times,
                    },
                })
            });
            let header_compression = commit.header_compression.map(|header| {
                json!({
                    "compressed_size": header.compressed_size,
                    "uncompressed_size": header.uncompressed_size,
                    "ratio_percent": header.ratio_percent,
                })
            });
            let id = format!("{:08x}", u32::from_le_bytes(commit.id));
            json!({
                "id": id,
                "size": commit.size,
                "header_size": commit.header_size,
                "data_size": commit.data_size,
                "name": commit.name,
                "description": commit.description,
                "cross_commit_reference_count": commit.cross_commit_references.as_ref().map(Vec::len),
                "uncompressed_size": commit.uncompressed_size,
                "ratio_percent": commit.ratio_percent,
                "header_encrypted": commit.header_encrypted,
                "data_encrypted": commit.data_encrypted,
                "encryption_algorithm": commit.encryption_algorithm.map(|algorithm| match algorithm {
                    ContentAead::Aes256Gcm => "aes-256-gcm",
                    ContentAead::ChaCha20Poly1305 => "chacha20-poly1305",
                }),
                "header_compression": header_compression,
                "details": details,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!(result))
}

fn references(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let references = operations::cross_commit_references_with_passwords(
        required_string(request, "archive")?,
        &passwords,
    )
    .map_err(|error| error.to_string())?;
    Ok(json!(references.into_iter().map(|reference| json!({
        "referencing_commit": format!("{:08x}", u32::from_le_bytes(reference.referencing_commit)),
        "source_commit": format!("{:08x}", u32::from_le_bytes(reference.source_commit)),
        "path": reference.path.as_str(),
    })).collect::<Vec<_>>()))
}

fn list(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let names = string_list(request, "commit_names")?;
    let selection = operations::CommitSelection {
        from: optional_string(request, "from")?,
        to: optional_string(request, "to")?,
        names: &names,
    };
    let toc = operations::list_archive_with_selection(
        required_string(request, "archive")?,
        selection,
        &passwords,
    )
    .map_err(|error| error.to_string())?;
    let entries = toc
        .iter()
        .map(|(path, entry)| match entry {
            zarlib::TocEntry::File(file) => json!({
                "path": path.as_str(),
                "type": "file",
                "size": file.size,
                "block_indices": file.block_indices,
                "checksum": file.checksum,
            }),
            zarlib::TocEntry::Directory => json!({
                "path": path.as_str(),
                "type": "directory",
            }),
            zarlib::TocEntry::Symlink { target } => json!({
                "path": path.as_str(),
                "type": "symlink",
                "target": target,
            }),
            zarlib::TocEntry::NamedPipe => json!({
                "path": path.as_str(),
                "type": "named_pipe",
            }),
            zarlib::TocEntry::Device { kind, major, minor } => json!({
                "path": path.as_str(),
                "type": "device",
                "device_kind": match kind {
                    zarlib::DeviceKind::Character => "character",
                    zarlib::DeviceKind::Block => "block",
                },
                "major": major,
                "minor": minor,
            }),
        })
        .collect::<Vec<_>>();
    Ok(json!(entries))
}

fn diff(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let diff = operations::diff_archive_with_passwords(
        required_string(request, "archive")?,
        required_string(request, "start")?,
        required_string(request, "end")?,
        &passwords,
    )
    .map_err(|error| error.to_string())?;
    let category = |entries: std::collections::BTreeMap<_, operations::DiffEntry>| {
        entries
            .into_iter()
            .map(|(path, entry): (zarlib::ArchivePath, _)| {
                (
                    path.as_str().to_owned(),
                    json!({
                        "old_size": entry.old_size,
                        "new_size": entry.new_size,
                    }),
                )
            })
            .collect::<Map<_, _>>()
    };
    Ok(json!({
        "added": category(diff.added),
        "removed": category(diff.removed),
        "changed": category(diff.changed),
    }))
}

fn grep(request: &Value) -> Result<Value, String> {
    let passwords = passwords(request)?;
    let results = operations::grep_archive(
        required_string(request, "archive")?,
        required_string(request, "file_filter")?,
        required_string(request, "pattern")?,
        operations::GrepOptions {
            before: integer_option(request, "before", 0_usize)?,
            after: integer_option(request, "after", 0_usize)?,
            to: optional_string(request, "to")?,
            passwords: Some(&passwords),
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(json!(
        results
            .into_iter()
            .map(|file| json!({
                "path": file.path.as_str(),
                "lines": file.lines.into_iter().map(|line| json!({
                    "line_number": line.line_number,
                    "bytes": line.bytes,
                    "is_match": line.is_match,
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>()
    ))
}

fn collision_policy(request: &Value) -> Result<CollisionPolicy, String> {
    match request
        .get("collision")
        .and_then(Value::as_str)
        .unwrap_or("rename")
    {
        "error" => Ok(CollisionPolicy::Error),
        "latest" => Ok(CollisionPolicy::Latest),
        "first" => Ok(CollisionPolicy::First),
        "rename" => Ok(CollisionPolicy::Rename),
        "ask" => Ok(CollisionPolicy::Ask),
        _ => Err("'collision' must be error, latest, first, rename, or ask".to_owned()),
    }
}

fn existing_policy(request: &Value) -> Result<ExistingPolicy, String> {
    match request
        .get("existing")
        .and_then(Value::as_str)
        .unwrap_or("error")
    {
        "overwrite" => Ok(ExistingPolicy::Overwrite),
        "skip" => Ok(ExistingPolicy::Skip),
        "error" => Ok(ExistingPolicy::Error),
        "ask" => Ok(ExistingPolicy::Ask),
        _ => Err("'existing' must be overwrite, skip, error, or ask".to_owned()),
    }
}

fn extract(request: &Value) -> Result<Value, String> {
    let archive = required_string(request, "archive")?;
    let destination = PathBuf::from(required_string(request, "destination")?);
    let filters = filters(request)?;
    let passwords = passwords(request)?;
    let dry_run = bool_option(request, "dry_run", false)?;
    let names = string_list(request, "commit_names")?;
    let selection = operations::CommitSelection {
        from: optional_string(request, "from")?,
        to: optional_string(request, "to")?,
        names: &names,
    };
    let options = ExtractionOptions {
        dry_run,
        to: selection.to,
        collision_policy: collision_policy(request)?,
        existing_policy: existing_policy(request)?,
        restore_metadata: bool_option(request, "restore_metadata", false)?,
        restore_symlinks: bool_option(request, "restore_symlinks", false)?,
        restore_devices: bool_option(request, "restore_devices", false)?,
        strip_top_level: bool_option(request, "strip_top_level", false)?,
    };
    let plan = if selection.from.is_some() || !names.is_empty() {
        operations::extract_archive_with_selection(
            archive,
            &destination,
            options,
            selection,
            &passwords,
            None,
            &filters,
            Default::default(),
        )
    } else {
        operations::extract_archive_with_passwords_progress_and_filters(
            archive,
            &destination,
            options,
            &passwords,
            None,
            &filters,
        )
    }
    .map_err(|error| error.to_string())?;
    let files = plan
        .files
        .into_iter()
        .map(|(path, entry, kind)| {
            let mut item = Map::new();
            item.insert("path".to_owned(), json!(path.to_string_lossy()));
            item.insert("size".to_owned(), json!(entry.size));
            item.insert("block_indices".to_owned(), json!(entry.block_indices));
            match kind {
                operations::ExtractedKind::File => {
                    item.insert("type".to_owned(), json!("file"));
                }
                operations::ExtractedKind::Symlink(target) => {
                    item.insert("type".to_owned(), json!("symlink"));
                    item.insert("target".to_owned(), json!(target));
                }
                operations::ExtractedKind::NamedPipe => {
                    item.insert("type".to_owned(), json!("named_pipe"));
                }
                operations::ExtractedKind::Device { kind, major, minor } => {
                    item.insert("type".to_owned(), json!("device"));
                    item.insert(
                        "device_kind".to_owned(),
                        json!(match kind {
                            zarlib::DeviceKind::Character => "character",
                            zarlib::DeviceKind::Block => "block",
                        }),
                    );
                    item.insert("major".to_owned(), json!(major));
                    item.insert("minor".to_owned(), json!(minor));
                }
            }
            Value::Object(item)
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "directories": plan.directories.iter().map(|path| path.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "files": files,
        "dry_run": dry_run,
    }))
}

fn extract_to_memory(request: &Value) -> Result<Value, String> {
    let filters = filters(request)?;
    let passwords = passwords(request)?;
    let names = string_list(request, "commit_names")?;
    let files =
        operations::extract_archive_to_memory_with_selection(
            required_string(request, "archive")?,
            operations::CommitSelection {
                from: optional_string(request, "from")?,
                to: optional_string(request, "to")?,
                names: &names,
            },
            &passwords,
            match request.get("size_limit") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_u64().ok_or_else(|| {
                    "'size_limit' must be a non-negative integer or null".to_owned()
                })?),
            },
            integer_option(request, "offset", 0_u64)?,
            &filters,
        )
        .map_err(|error| error.to_string())?;
    let contents = files
        .into_iter()
        .map(|(path, bytes)| (path, json!(bytes)))
        .collect::<Map<_, _>>();
    Ok(json!(contents))
}

fn execute(operation: &str, request: &Value) -> Result<Value, String> {
    match operation {
        "create_archive" => create(request),
        "add_archive" => add(request),
        "remove_archive" => remove(request),
        "read_custom_metadata" => read_custom_metadata(request),
        "update_custom_metadata" => update_custom_metadata(request),
        "update_commit_details" => update_commit_details(request),
        "join_archive" => join(request),
        "undo_archive" => undo(request),
        "remove_archive_commits" => remove_archive_commits(request),
        "encrypt_archive_commits" => encrypt_commits(request),
        "decrypt_archive_commits" => decrypt_commits(request),
        "check_archive" => check(request),
        "info_archive" => info(request),
        "cross_commit_references" => references(request),
        "list_archive" => list(request),
        "diff_archive" => diff(request),
        "grep_archive" => grep(request),
        "extract_archive" => extract(request),
        "extract_archive_to_memory" => extract_to_memory(request),
        _ => Err(format!("unknown operation: {operation}")),
    }
}

/// Execute a pyzarlib-compatible operation using JSON request and response data.
///
/// The request must be a JSON object. Operation errors and malformed requests
/// are returned as descriptive strings.
pub fn execute_json(operation: &str, request_json: &str) -> Result<String, String> {
    let request: Value = serde_json::from_str(request_json)
        .map_err(|error| format!("invalid request JSON: {error}"))?;
    if !request.is_object() {
        return Err("request JSON must be an object".to_owned());
    }
    let response = execute(operation, &request)?;
    serde_json::to_string(&response).map_err(|error| error.to_string())
}

fn write_string(output: *mut *mut c_char, value: String) -> Result<(), ()> {
    let value = CString::new(value).map_err(|_| ())?;
    unsafe {
        *output = value.into_raw();
    }
    Ok(())
}

/// Execute a pyzarlib-compatible operation using JSON request and response data.
///
/// The function returns 0 on success and writes an allocated JSON response to
/// `response_json`. On failure it returns 1 and writes an allocated message to
/// `error_message`. Release returned strings with [`czarlib_string_free`].
///
/// # Safety
/// `operation`, `request_json`, `response_json`, and `error_message` must point
/// to valid C strings / writable pointer slots. The output pointers must not
/// alias each other.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn czarlib_execute_json(
    operation: *const c_char,
    request_json: *const c_char,
    response_json: *mut *mut c_char,
    error_message: *mut *mut c_char,
) -> i32 {
    if operation.is_null()
        || request_json.is_null()
        || response_json.is_null()
        || error_message.is_null()
        || response_json == error_message
    {
        return 2;
    }
    unsafe {
        *response_json = std::ptr::null_mut();
        *error_message = std::ptr::null_mut();
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let operation = unsafe { CStr::from_ptr(operation) }
            .to_str()
            .map_err(|_| "operation name is not valid UTF-8".to_owned())?;
        let request_json = unsafe { CStr::from_ptr(request_json) }
            .to_str()
            .map_err(|_| "request JSON is not valid UTF-8".to_owned())?;
        execute_json(operation, request_json)
    }));
    match result {
        Ok(Ok(response)) => {
            if write_string(response_json, response).is_ok() {
                0
            } else {
                2
            }
        }
        Ok(Err(error)) => {
            if write_string(error_message, error).is_ok() {
                1
            } else {
                2
            }
        }
        Err(_) => {
            let _ = write_string(error_message, "internal Rust panic".to_owned());
            3
        }
    }
}

#[repr(C)]
pub struct CBytes {
    data: *const u8,
    length: usize,
}

#[repr(C)]
pub struct CCommitPassword {
    commit: *const c_char,
    password: CBytes,
}

unsafe fn bytes_from_c(value: &CBytes) -> Result<Vec<u8>, String> {
    if value.data.is_null() || value.length > isize::MAX as usize {
        return Err("invalid password buffer".into());
    }
    Ok(unsafe { std::slice::from_raw_parts(value.data, value.length) }.to_vec())
}

unsafe fn text_from_c<'a>(value: *const c_char, name: &str) -> Result<&'a str, String> {
    if value.is_null() {
        return Err(format!("{name} must not be null"));
    }
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map_err(|_| format!("{name} is not valid UTF-8"))
}

/// Remove selected archive commits using binary passwords.
///
/// # Safety
/// Pointers must be valid and aligned for the documented reads and writes,
/// including C strings and array contents. Output slots must not alias each
/// other or any input and must remain valid until the call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn czarlib_remove_archive_commits(
    archive: *const c_char,
    commits: *const *const c_char,
    commit_count: usize,
    output: *const c_char,
    default_password: *const CBytes,
    passwords: *const CCommitPassword,
    password_count: usize,
    replay_validated: *mut i32,
    error_message: *mut *mut c_char,
) -> i32 {
    if replay_validated.is_null()
        || !replay_validated.is_aligned()
        || error_message.is_null()
        || !error_message.is_aligned()
    {
        return 2;
    }
    unsafe {
        *replay_validated = 0;
        *error_message = std::ptr::null_mut();
    }
    if archive.is_null()
        || commit_count > isize::MAX as usize / std::mem::size_of::<*const c_char>()
        || (commit_count != 0 && (commits.is_null() || !commits.is_aligned()))
        || password_count > isize::MAX as usize / std::mem::size_of::<CCommitPassword>()
        || (password_count != 0 && (passwords.is_null() || !passwords.is_aligned()))
        || (!default_password.is_null() && !default_password.is_aligned())
    {
        return 2;
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<bool, String> {
        let archive = unsafe { text_from_c(archive, "archive") }?;
        let output = if output.is_null() {
            None
        } else {
            Some(unsafe { text_from_c(output, "output") }?)
        };
        let commits = if commit_count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(commits, commit_count) }
        };
        let commits = commits
            .iter()
            .map(|&commit| unsafe { text_from_c(commit, "commit ID") }.map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let default = if default_password.is_null() {
            None
        } else {
            Some(unsafe { bytes_from_c(&*default_password) }?)
        };
        let mut set = operations::PasswordSet::new(default);
        let entries = if password_count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(passwords, password_count) }
        };
        let mut seen = std::collections::HashSet::new();
        for entry in entries {
            let commit = unsafe { text_from_c(entry.commit, "password commit ID") }?;
            let id = operations::parse_commit_id(commit).map_err(|e| e.to_string())?;
            if !seen.insert(id) {
                return Err(format!("duplicate password for commit {commit}"));
            }
            set.insert_for_commit(id, unsafe { bytes_from_c(&entry.password) }?);
        }
        operations::remove_archive_commits_with_passwords(archive, &commits, output, &set)
            .map(|result| result.replay_validated)
            .map_err(|error| error.to_string())
    }));
    match result {
        Ok(Ok(validated)) => {
            unsafe { *replay_validated = i32::from(validated) };
            0
        }
        Ok(Err(message)) => {
            if write_string(error_message, message.replace('\0', "\\0")).is_ok() {
                1
            } else {
                2
            }
        }
        Err(_) => {
            let _ = write_string(error_message, "internal Rust panic".to_owned());
            3
        }
    }
}

/// Release a string returned by [`czarlib_execute_json`].
///
/// # Safety
/// `value` must be null or a string previously returned by
/// [`czarlib_execute_json`] and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn czarlib_string_free(value: *mut c_char) {
    if !value.is_null() {
        unsafe {
            drop(CString::from_raw(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::execute_json;
    use serde_json::{Value, json};
    use std::io::Write;

    #[test]
    fn typed_commit_removal_accepts_binary_passwords_and_checks_duplicates() {
        use super::{CBytes, CCommitPassword, czarlib_remove_archive_commits, czarlib_string_free};
        use std::ffi::CString;
        use zarlib::operations::{CommitRangeOptions, PasswordSet, encrypt_archive_commits};
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let archive = directory.path().join("source.zar");
        let output = directory.path().join("output.zar");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        execute_json(
            "create_archive",
            &json!({"archive": archive, "paths": [first]}).to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &json!({"archive": archive, "paths": [second]}).to_string(),
        )
        .unwrap();
        let secret = [0, 0xff, 42];
        encrypt_archive_commits(
            archive.to_str().unwrap(),
            CommitRangeOptions {
                from_id: "00000002",
                to_id: "00000002",
                output: None,
                passwords: &PasswordSet::default(),
                strict: true,
            },
            &secret,
            zarlib::ContentAead::Aes256Gcm,
            zarlib::EncryptionScope::HeaderAndData,
        )
        .unwrap();
        let archive = CString::new(archive.to_str().unwrap()).unwrap();
        let output = CString::new(output.to_str().unwrap()).unwrap();
        let first_id = CString::new("00000001").unwrap();
        let second_id = CString::new("00000002").unwrap();
        let selected = [first_id.as_ptr()];
        let mut validated = -1;
        let mut error = std::ptr::null_mut();
        let call = |entries: &[CCommitPassword],
                    validated: &mut i32,
                    error: &mut *mut std::ffi::c_char| unsafe {
            czarlib_remove_archive_commits(
                archive.as_ptr(),
                selected.as_ptr(),
                selected.len(),
                output.as_ptr(),
                std::ptr::null(),
                entries.as_ptr(),
                entries.len(),
                validated,
                error,
            )
        };
        assert_eq!(call(&[], &mut validated, &mut error), 1);
        assert_eq!(validated, 0);
        assert!(!error.is_null());
        unsafe { czarlib_string_free(error) };
        let entries = [CCommitPassword {
            commit: second_id.as_ptr(),
            password: CBytes {
                data: secret.as_ptr(),
                length: secret.len(),
            },
        }];
        assert_eq!(call(&entries, &mut validated, &mut error), 0);
        assert_eq!(validated, 1);
        assert!(error.is_null());
        let duplicate = [
            CCommitPassword {
                commit: second_id.as_ptr(),
                password: CBytes {
                    data: secret.as_ptr(),
                    length: secret.len(),
                },
            },
            CCommitPassword {
                commit: second_id.as_ptr(),
                password: CBytes {
                    data: secret.as_ptr(),
                    length: secret.len(),
                },
            },
        ];
        assert_eq!(call(&duplicate, &mut validated, &mut error), 1);
        assert_eq!(validated, 0);
        assert!(!error.is_null());
        unsafe { czarlib_string_free(error) };
    }

    #[test]
    fn commit_details_json_create_update_and_remove() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input");
        let archive = directory.path().join("archive.zar");
        std::fs::write(&input, b"data").unwrap();
        let create = serde_json::json!({"archive": archive, "paths": [input], "commit_name": "first", "commit_description": "initial"});
        execute_json("create_archive", &create.to_string()).unwrap();
        let update = serde_json::json!({"archive": archive, "commit": "00000001", "name": "new", "description": null});
        execute_json("update_commit_details", &update.to_string()).unwrap();
        let info = serde_json::json!({"archive": archive});
        let result: serde_json::Value =
            serde_json::from_str(&execute_json("info_archive", &info.to_string()).unwrap())
                .unwrap();
        assert_eq!(result[0]["name"], "new");
        assert!(result[0]["description"].is_null());
        assert!(
            execute_json(
                "update_commit_details",
                &serde_json::json!({"archive": archive, "commit": "00000001", "name": 1})
                    .to_string()
            )
            .is_err()
        );
    }

    #[test]
    fn diff_json_returns_directional_size_maps() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.txt");
        let archive = directory.path().join("archive.zar");
        std::fs::write(&input, b"old").unwrap();
        let request = serde_json::json!({"archive": archive, "paths": [input]});
        execute_json("create_archive", &request.to_string()).unwrap();
        std::fs::write(&input, b"newer").unwrap();
        execute_json("add_archive", &request.to_string()).unwrap();
        let request = serde_json::json!({
            "archive": archive, "start": "00000001", "end": "00000002"
        });
        let result: serde_json::Value =
            serde_json::from_str(&execute_json("diff_archive", &request.to_string()).unwrap())
                .unwrap();
        assert_eq!(
            result,
            serde_json::json!({
                "added": {}, "removed": {},
                "changed": {"input.txt": {"old_size": 3, "new_size": 5}}
            })
        );
        assert!(
            execute_json(
                "diff_archive",
                r#"{"archive":"missing","start":"bad","end":"bad"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn commit_selection_json_lists_and_extracts_referenced_content() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let archive = directory.path().join("archive.zar");
        std::fs::write(&first, b"same").unwrap();
        std::fs::write(&second, b"same").unwrap();
        execute_json(
            "create_archive",
            &json!({
                "archive": archive, "paths": [first], "commit_name": "first"
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &json!({
                "archive": archive, "paths": [second], "commit_name": "backup_1"
            })
            .to_string(),
        )
        .unwrap();
        for request in [
            json!({"archive": archive, "from": "00000002", "to": "00000002"}),
            json!({"archive": archive, "commit_names": ["backup_*"]}),
        ] {
            let list: Value =
                serde_json::from_str(&execute_json("list_archive", &request.to_string()).unwrap())
                    .unwrap();
            assert_eq!(list.as_array().unwrap().len(), 1);
            assert_eq!(list[0]["path"], "second");
            let memory: Value = serde_json::from_str(
                &execute_json("extract_archive_to_memory", &request.to_string()).unwrap(),
            )
            .unwrap();
            assert_eq!(memory, json!({"second": [115, 97, 109, 101]}));
            let destination = directory.path().join(if request.get("from").is_some() {
                "range"
            } else {
                "names"
            });
            let mut disk_request = request;
            disk_request["destination"] = json!(destination);
            execute_json("extract_archive", &disk_request.to_string()).unwrap();
            assert_eq!(std::fs::read(destination.join("second")).unwrap(), b"same");
            assert!(!destination.join("first").exists());
        }
        assert!(
            execute_json(
                "list_archive",
                &json!({
                    "archive": archive, "commit_names": [4]
                })
                .to_string()
            )
            .is_err()
        );
    }

    #[test]
    fn grep_json_preserves_bytes_context_and_reports_invalid_arguments() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.txt");
        let archive = directory.path().join("archive.zar");
        std::fs::write(&input, b"before\n\xffmatch\nafter\n").unwrap();
        execute_json(
            "create_archive",
            &serde_json::json!({
                "archive": archive, "paths": [input]
            })
            .to_string(),
        )
        .unwrap();
        let request = serde_json::json!({
            "archive": archive, "file_filter": "*.txt", "pattern": "match",
            "before": 1, "after": 1
        });
        let result: serde_json::Value =
            serde_json::from_str(&execute_json("grep_archive", &request.to_string()).unwrap())
                .unwrap();
        assert_eq!(
            result,
            serde_json::json!([{
                "path": "input.txt",
                "lines": [
                    {"line_number": 1, "bytes": [98,101,102,111,114,101], "is_match": false},
                    {"line_number": 2, "bytes": [255,109,97,116,99,104], "is_match": true},
                    {"line_number": 3, "bytes": [97,102,116,101,114], "is_match": false}
                ]
            }])
        );
        let mut fancy = request.clone();
        fancy["pattern"] = serde_json::json!("(?<=mat)ch");
        let result: serde_json::Value =
            serde_json::from_str(&execute_json("grep_archive", &fancy.to_string()).unwrap())
                .unwrap();
        assert_eq!(result[0]["lines"][1]["is_match"], true);
        let mut bad = request;
        bad["before"] = serde_json::json!(-1);
        assert!(
            execute_json("grep_archive", &bad.to_string())
                .unwrap_err()
                .contains("before")
        );
        bad["before"] = serde_json::json!(0);
        bad["pattern"] = serde_json::json!("(");
        assert!(execute_json("grep_archive", &bad.to_string()).is_err());
    }

    #[test]
    fn grep_json_accepts_commit_passwords() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.txt");
        let archive = directory.path().join("encrypted.zar");
        std::fs::write(&input, b"secret").unwrap();
        execute_json(
            "create_archive",
            &serde_json::json!({
                "archive": archive, "paths": [input], "password": "secret"
            })
            .to_string(),
        )
        .unwrap();
        let mut request = serde_json::json!({
            "archive": archive, "file_filter": "*", "pattern": "secret"
        });
        assert!(execute_json("grep_archive", &request.to_string()).is_err());
        request["passwords"] = serde_json::json!({"00000001": "secret"});
        let result: serde_json::Value =
            serde_json::from_str(&execute_json("grep_archive", &request.to_string()).unwrap())
                .unwrap();
        assert_eq!(result[0]["lines"][0]["bytes"], serde_json::json!(b"secret"));
        request["passwords"] = serde_json::json!({"00000001": "wrong"});
        assert!(execute_json("grep_archive", &request.to_string()).is_err());
    }

    #[test]
    fn reports_cross_commit_references_and_info_counts() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        let archive = directory.path().join("archive.zar");
        std::fs::write(&first, b"the same content").unwrap();
        std::fs::write(&second, b"the same content").unwrap();
        for (operation, path) in [("create_archive", first), ("add_archive", second)] {
            execute_json(
                operation,
                &serde_json::json!({"archive": archive, "paths": [path]}).to_string(),
            )
            .unwrap();
        }
        let request = serde_json::json!({"archive": archive}).to_string();
        let references: serde_json::Value =
            serde_json::from_str(&execute_json("cross_commit_references", &request).unwrap())
                .unwrap();
        assert_eq!(references.as_array().unwrap().len(), 1);
        assert_eq!(references[0]["path"], "second.txt");
        let info: serde_json::Value =
            serde_json::from_str(&execute_json("info_archive", &request).unwrap()).unwrap();
        assert_eq!(info[1]["cross_commit_reference_count"], 1);
    }

    #[test]
    fn timestamp_options_and_renamed_key_are_checked() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        let archive = directory.path().join("timestamps.zar");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        for operation in ["create_archive", "add_archive"] {
            let request = serde_json::json!({
                "archive": archive,
                "paths": [first],
                "save_dates": false,
            });
            assert!(
                execute_json(operation, &request.to_string())
                    .unwrap_err()
                    .contains("save_modification_time")
            );
        }
        let created = std::fs::metadata(&first).unwrap().created().is_ok()
            && std::fs::metadata(&second).unwrap().created().is_ok();
        let accessed = std::fs::metadata(&first).unwrap().accessed().is_ok()
            && std::fs::metadata(&second).unwrap().accessed().is_ok();
        for (operation, path) in [("create_archive", first), ("add_archive", second)] {
            let request = serde_json::json!({
                "archive": archive,
                "paths": [path],
                "save_modification_time": true,
                "save_creation_time": created,
                "save_access_time": accessed,
            });
            execute_json(operation, &request.to_string()).unwrap();
        }
        let info = execute_json(
            "info_archive",
            &serde_json::json!({"archive": archive, "verbose": true}).to_string(),
        )
        .unwrap();
        let info: serde_json::Value = serde_json::from_str(&info).unwrap();
        for commit in info.as_array().unwrap() {
            assert_eq!(commit["details"]["entry_metadata"]["modification_times"], 1);
            assert_eq!(
                commit["details"]["entry_metadata"]["creation_times"],
                u64::from(created)
            );
            assert_eq!(
                commit["details"]["entry_metadata"]["access_times"],
                u64::from(accessed)
            );
        }
    }

    #[test]
    fn create_archive_json_imports_zip_paths() {
        let directory = tempfile::tempdir().unwrap();
        let zip_path = directory.path().join("source.zip");
        let archive_path = directory.path().join("converted.zar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        zip.start_file(
            "inside/file.txt",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(b"from JSON").unwrap();
        zip.finish().unwrap();

        let response = execute_json(
            "create_archive",
            &serde_json::json!({
                "archive": archive_path,
                "paths": [zip_path],
            })
            .to_string(),
        )
        .unwrap();
        assert!(response.contains("\"block_size\""));

        let contents = execute_json(
            "extract_archive_to_memory",
            &serde_json::json!({ "archive": archive_path }).to_string(),
        )
        .unwrap();
        let contents: serde_json::Value = serde_json::from_str(&contents).unwrap();
        assert_eq!(contents["inside/file.txt"], serde_json::json!(b"from JSON"));
    }

    #[test]
    fn undo_archive_json_removes_tail_and_preserves_first_commit() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        let archive = directory.path().join("undo.zar");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        execute_json(
            "create_archive",
            &serde_json::json!({"archive": archive, "paths": [first]}).to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &serde_json::json!({"archive": archive, "paths": [second]}).to_string(),
        )
        .unwrap();
        execute_json(
            "undo_archive",
            &serde_json::json!({"archive": archive, "commits": 1}).to_string(),
        )
        .unwrap();

        let report = execute_json(
            "check_archive",
            &serde_json::json!({"archive": archive}).to_string(),
        )
        .unwrap();
        assert!(report.contains("\"commits\":1"));
        let error = execute_json(
            "undo_archive",
            &serde_json::json!({"archive": archive, "commits": 1}).to_string(),
        )
        .unwrap_err();
        assert!(error.contains("first commit must be retained"));
    }

    #[test]
    fn remove_archive_commits_json_preserves_source_and_reports_replay() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        let archive = directory.path().join("source.zar");
        let output = directory.path().join("output.zar");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        execute_json(
            "create_archive",
            &serde_json::json!({"archive": archive, "paths": [first]}).to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &serde_json::json!({"archive": archive, "paths": [second]}).to_string(),
        )
        .unwrap();
        let request = serde_json::json!({
            "archive": archive, "commits": ["00000002"], "output": output
        });
        let result: serde_json::Value = serde_json::from_str(
            &execute_json("remove_archive_commits", &request.to_string()).unwrap(),
        )
        .unwrap();
        assert_eq!(result["replay_validated"], true);
        for (path, expected) in [(&archive, 2), (&output, 1)] {
            let report: serde_json::Value = serde_json::from_str(
                &execute_json(
                    "check_archive",
                    &serde_json::json!({"archive": path}).to_string(),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(report["commits"], expected);
        }
        assert!(
            execute_json(
                "remove_archive_commits",
                &serde_json::json!({"archive": archive, "commits": ["bad"]}).to_string()
            )
            .is_err()
        );
    }

    #[test]
    fn transforms_commit_with_a_different_password_outside_the_range() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.txt");
        let archive = directory.path().join("source.zar");
        let output = directory.path().join("transformed.zar");
        std::fs::write(&input, b"alpha contents").unwrap();
        execute_json(
            "create_archive",
            &serde_json::json!({
                "archive": archive, "paths": [input], "password": "secret",
                "aead": "chacha20-poly1305", "block_size": 65536,
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &serde_json::json!({
                "archive": archive, "paths": [input], "password": "second-secret",
                "passwords": {"00000001": "secret"}, "encryption_scope": "data",
                "aead": "aes-256-gcm", "block_size": 65536,
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "encrypt_archive_commits",
            &serde_json::json!({
                "archive": archive, "from_id": "00000001", "to_id": "00000001",
                "output": output, "new_password": "transformed-secret",
                "passwords": {"00000001": "secret", "00000002": "second-secret"},
                "aead": "chacha20-poly1305",
                "encryption_scope": "header-and-data", "strict": true,
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "check_archive",
            &serde_json::json!({
                "archive": output,
                "passwords": {"00000001": "transformed-secret", "00000002": "second-secret"},
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "decrypt_archive_commits",
            &serde_json::json!({
                "archive": output, "from_id": "00000001", "to_id": "00000001",
                "passwords": {"00000001": "transformed-secret", "00000002": "second-secret"},
                "strict": true,
            })
            .to_string(),
        )
        .unwrap();
        execute_json(
            "check_archive",
            &serde_json::json!({"archive": output, "password": "second-secret"}).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn encrypt_and_decrypt_archive_commits_json_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        let archive = directory.path().join("source.zar");
        let output = directory.path().join("encrypted.zar");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        execute_json(
            "create_archive",
            &serde_json::json!({"archive": archive, "paths": [first]}).to_string(),
        )
        .unwrap();
        execute_json(
            "add_archive",
            &serde_json::json!({"archive": archive, "paths": [second]}).to_string(),
        )
        .unwrap();
        execute_json(
            "encrypt_archive_commits",
            &serde_json::json!({
                "archive": archive,
                "from_id": "00000002",
                "to_id": "00000002",
                "output": output,
                "new_password": "current password",
                "aead": "chacha20-poly1305",
                "encryption_scope": "header-and-data",
                "strict": true,
            })
            .to_string(),
        )
        .unwrap();
        let info: serde_json::Value = serde_json::from_str(
            &execute_json(
                "info_archive",
                &serde_json::json!({"archive": output}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(info[1]["header_encrypted"], true);
        assert_eq!(info[1]["data_encrypted"], true);

        execute_json(
            "decrypt_archive_commits",
            &serde_json::json!({
                "archive": output,
                "from_id": "00000002",
                "to_id": "00000002",
                "password": "current password",
                "strict": true,
            })
            .to_string(),
        )
        .unwrap();
        let info: serde_json::Value = serde_json::from_str(
            &execute_json(
                "info_archive",
                &serde_json::json!({"archive": output}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(info[1]["header_encrypted"], false);
        assert_eq!(info[1]["data_encrypted"], false);
    }
}

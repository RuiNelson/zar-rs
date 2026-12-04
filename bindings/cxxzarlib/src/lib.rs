#[cxx::bridge(namespace = "cxxzarlib")]
mod ffi {
    struct CommitPassword {
        commit: String,
        password: Vec<u8>,
    }

    struct RemoveCommitsOptions {
        output: String,
        has_output: bool,
        password: Vec<u8>,
        has_password: bool,
        passwords: Vec<CommitPassword>,
    }

    extern "Rust" {
        fn execute_json(operation: &str, request_json: &str) -> Result<String>;
        fn remove_archive_commits(
            archive: &str,
            commits: &Vec<String>,
            options: &RemoveCommitsOptions,
        ) -> Result<bool>;
    }
}

fn remove_archive_commits(
    archive: &str,
    commits: &Vec<String>,
    options: &ffi::RemoveCommitsOptions,
) -> Result<bool, String> {
    std::panic::catch_unwind(|| {
        let default = options.has_password.then(|| options.password.clone());
        let mut passwords = zarlib::operations::PasswordSet::new(default);
        let mut seen = std::collections::HashSet::new();
        for entry in &options.passwords {
            let id = zarlib::operations::parse_commit_id(&entry.commit)
                .map_err(|error| error.to_string())?;
            if !seen.insert(id) {
                return Err(format!("duplicate password for commit {}", entry.commit));
            }
            passwords.insert_for_commit(id, entry.password.clone());
        }
        let output = options.has_output.then_some(options.output.as_str());
        zarlib::operations::remove_archive_commits_with_passwords(
            archive, commits, output, &passwords,
        )
        .map(|result| result.replay_validated)
        .map_err(|error| error.to_string())
    })
    .map_err(|_| "internal Rust panic".to_owned())?
}

fn execute_json(operation: &str, request_json: &str) -> Result<String, String> {
    std::panic::catch_unwind(|| czarlib::execute_json(operation, request_json))
        .map_err(|_| "internal Rust panic".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::{execute_json, ffi, remove_archive_commits};

    #[test]
    fn reports_invalid_json() {
        let error = execute_json("info_archive", "{").unwrap_err();
        assert!(error.contains("invalid request JSON"));
    }

    #[test]
    fn reports_unknown_operation() {
        let error = execute_json("not_an_operation", "{}").unwrap_err();
        assert!(error.contains("unknown operation"));
    }

    #[test]
    fn rejects_duplicate_password_ids_even_with_different_case() {
        let options = ffi::RemoveCommitsOptions {
            output: String::new(),
            has_output: false,
            password: Vec::new(),
            has_password: false,
            passwords: vec![
                ffi::CommitPassword {
                    commit: "000000aA".into(),
                    password: vec![0, 255],
                },
                ffi::CommitPassword {
                    commit: "000000AA".into(),
                    password: vec![1],
                },
            ],
        };
        let error =
            remove_archive_commits("unused", &vec!["00000001".into()], &options).unwrap_err();
        assert!(error.contains("duplicate password"));
    }
}

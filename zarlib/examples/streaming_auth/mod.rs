use std::path::PathBuf;

pub use zarlib::auth::*;

#[derive(Debug, clap::Args)]
pub struct ClientArgs {
    #[arg(long, requires_all = ["password_file", "tls_ca"], help = "Authentication username")]
    pub username: Option<String>,
    #[arg(long, requires_all = ["username", "tls_ca"], help = "File containing the authentication password")]
    pub password_file: Option<PathBuf>,
}

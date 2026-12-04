use std::error::Error;
use std::path::PathBuf;

use clap::Parser;

#[allow(dead_code)]
mod streaming_auth;

#[derive(Parser)]
#[command(about = "Generate a streaming server user record")]
struct Args {
    username: String,
    password_file: PathBuf,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    if !streaming_auth::valid_username(&args.username) {
        return Err("invalid username".into());
    }
    let password = streaming_auth::read_password(&args.password_file)
        .map_err(|error| error as Box<dyn Error>)?;
    println!(
        "{}:{}",
        args.username,
        streaming_auth::hash_password(&password).map_err(|error| error as Box<dyn Error>)?
    );
    Ok(())
}

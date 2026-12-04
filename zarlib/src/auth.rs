//! Username and password authentication for streaming applications.
//!
//! The user database contains newline-separated `username:argon2id-phc` records.

use std::collections::HashMap;
use std::error::Error;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use zeroize::Zeroizing;

const MAX_USERS_FILE: u64 = 1024 * 1024;
const MAGIC: &[u8; 8] = b"ZARAUT01";
const RESPONSE_MAGIC: &[u8; 8] = b"ZARRES01";
/// Maximum username length in bytes.
pub const MAX_USERNAME: usize = 64;
/// Maximum password length in bytes.
pub const MAX_PASSWORD: usize = 256;

/// Password hashes for a set of named users.
pub struct Users {
    hashes: HashMap<String, String>,
    dummy_hash: String,
}

#[derive(Debug)]
struct Window {
    started: Instant,
    attempts: u32,
}

/// A shared fixed-window limit on login attempts, including successful attempts.
///
/// Unknown users share one bucket. State is bounded by the user database and is
/// local to this process; distributed applications need a shared external limit.
#[derive(Debug)]
pub struct AttemptLimiter {
    max_attempts: u32,
    interval: Duration,
    windows: Mutex<HashMap<Option<String>, Window>>,
}

impl AttemptLimiter {
    /// Creates a limiter with a nonzero attempt count and interval.
    pub fn new(
        max_attempts: u32,
        interval: Duration,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
        if max_attempts == 0 || interval.is_zero() {
            return Err("authentication rate limit must be nonzero".into());
        }
        Ok(Self {
            max_attempts,
            interval,
            windows: Mutex::new(HashMap::new()),
        })
    }

    fn allow(&self, username: Option<&str>) -> bool {
        let Ok(mut windows) = self.windows.lock() else {
            return false;
        };
        let now = Instant::now();
        let window = windows
            .entry(username.map(str::to_owned))
            .or_insert(Window {
                started: now,
                attempts: 0,
            });
        if now.duration_since(window.started) >= self.interval {
            window.started = now;
            window.attempts = 0;
        }
        if window.attempts >= self.max_attempts {
            return false;
        }
        window.attempts += 1;
        true
    }
}

impl Default for AttemptLimiter {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            interval: Duration::from_secs(60),
            windows: Mutex::new(HashMap::new()),
        }
    }
}

impl std::fmt::Debug for Users {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Users").finish_non_exhaustive()
    }
}

/// Reads 1 to 256 raw password bytes, including any newline, into zeroizing memory.
pub fn read_password(path: &Path) -> Result<Zeroizing<Vec<u8>>, Box<dyn Error + Send + Sync>> {
    let mut password = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD + 1));
    std::fs::File::open(path)?
        .take((MAX_PASSWORD + 1) as u64)
        .read_to_end(&mut password)?;
    if password.is_empty() || password.len() > MAX_PASSWORD {
        return Err("password file must contain 1 to 256 bytes".into());
    }
    Ok(password)
}

/// Returns whether a username is valid for this protocol and database.
pub fn valid_username(username: &str) -> bool {
    !username.is_empty()
        && username.len() <= MAX_USERNAME
        && username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

/// Generates a salted Argon2id password hash in PHC format.
pub fn hash_password(password: &[u8]) -> Result<String, Box<dyn Error + Send + Sync>> {
    if password.is_empty() || password.len() > MAX_PASSWORD {
        return Err("password must contain 1 to 256 bytes".into());
    }
    Ok(Argon2::default().hash_password(password)?.to_string())
}

impl Users {
    /// Loads a nonempty, bounded database and rejects malformed or duplicate records.
    pub fn from_reader(reader: impl Read) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let mut contents = String::new();
        reader
            .take(MAX_USERS_FILE + 1)
            .read_to_string(&mut contents)?;
        if contents.len() as u64 > MAX_USERS_FILE {
            return Err("user database is too large".into());
        }
        let mut hashes = HashMap::new();
        for line in contents.lines().filter(|line| !line.is_empty()) {
            let (username, hash) = line.split_once(':').ok_or("invalid user record")?;
            if !valid_username(username) || !hash.starts_with("$argon2id$v=19$") {
                return Err("invalid user record".into());
            }
            PasswordHash::new(hash)?;
            if hashes
                .insert(username.to_owned(), hash.to_owned())
                .is_some()
            {
                return Err("duplicate user".into());
            }
        }
        if hashes.is_empty() {
            return Err("user database is empty".into());
        }
        let mut dummy_password = Zeroizing::new([0_u8; 32]);
        getrandom::fill(dummy_password.as_mut())?;
        Ok(Self {
            hashes,
            dummy_hash: hash_password(dummy_password.as_ref())?,
        })
    }

    /// Verifies a password, including a dummy verification for unknown users.
    pub fn verify(&self, username: &str, password: &[u8]) -> bool {
        let hash = self.hashes.get(username);
        let stored = hash.unwrap_or(&self.dummy_hash);
        PasswordHash::new(stored).is_ok_and(|parsed| {
            Argon2::default().verify_password(password, &parsed).is_ok() && hash.is_some()
        })
    }

    /// Verifies credentials after reserving a per-user attempt.
    pub fn authenticate(&self, username: &str, password: &[u8], limiter: &AttemptLimiter) -> bool {
        let known = self.hashes.contains_key(username).then_some(username);
        limiter.allow(known)
            && valid_username(username)
            && !password.is_empty()
            && password.len() <= MAX_PASSWORD
            && self.verify(username, password)
    }
}

/// Sends credentials over TLS and checks the server's authentication response.
pub fn authenticate_client(
    socket: &mut crate::tls::Connection,
    username: &str,
    password: &[u8],
) -> Result<(), Box<dyn Error + Send + Sync>> {
    if !socket.is_tls_client() {
        return Err("client authentication requires a verified TLS client connection".into());
    }
    if !valid_username(username) || password.is_empty() || password.len() > MAX_PASSWORD {
        return Err("invalid authentication credentials".into());
    }
    socket.write_all(MAGIC)?;
    socket.write_all(&(username.len() as u16).to_be_bytes())?;
    socket.write_all(&(password.len() as u16).to_be_bytes())?;
    socket.write_all(username.as_bytes())?;
    socket.write_all(password)?;
    socket.flush()?;
    let mut response = [0_u8; 9];
    socket.read_exact(&mut response)?;
    if &response[..8] != RESPONSE_MAGIC || response[8] != 0 {
        return Err("authentication failed".into());
    }
    Ok(())
}

/// Authenticates a TLS client with a rate limit and returns its verified username.
pub fn authenticate_server(
    socket: &mut crate::tls::Connection,
    users: &Users,
    limiter: &AttemptLimiter,
) -> Result<String, Box<dyn Error + Send + Sync>> {
    if !socket.is_tls_server() {
        return Err("server authentication requires a TLS server connection".into());
    }
    let mut header = [0_u8; 12];
    socket.read_exact(&mut header)?;
    if &header[..8] != MAGIC {
        return Err("invalid authentication protocol".into());
    }
    let username_len = u16::from_be_bytes([header[8], header[9]]) as usize;
    let password_len = u16::from_be_bytes([header[10], header[11]]) as usize;
    if username_len == 0
        || username_len > MAX_USERNAME
        || password_len == 0
        || password_len > MAX_PASSWORD
    {
        return Err("invalid authentication credentials".into());
    }
    let mut username = vec![0_u8; username_len];
    let mut password = Zeroizing::new(vec![0_u8; password_len]);
    socket.read_exact(&mut username)?;
    socket.read_exact(&mut password)?;
    let username = std::str::from_utf8(&username).ok();
    let valid = username.is_some_and(|name| users.authenticate(name, &password, limiter));
    socket.write_all(RESPONSE_MAGIC)?;
    socket.write_all(&[u8::from(!valid)])?;
    socket.flush()?;
    if !valid {
        return Err("authentication failed".into());
    }
    Ok(username.ok_or("invalid username")?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_salted_user_hashes_and_rejects_bad_records() {
        let hash = hash_password(b"correct password").unwrap();
        let users = Users::from_reader(format!("alice:{hash}\n").as_bytes()).unwrap();
        assert!(users.verify("alice", b"correct password"));
        assert!(!users.verify("alice", b"wrong password"));
        assert!(!users.verify("unknown", b"correct password"));
        assert!(Users::from_reader(format!("alice:{hash}\nalice:{hash}\n").as_bytes()).is_err());
        assert!(Users::from_reader(b"alice:plaintext\n".as_slice()).is_err());
        assert!(Users::from_reader(b"".as_slice()).is_err());
    }

    #[test]
    fn limits_attempts_per_user_and_shares_unknown_bucket() {
        let hash = hash_password(b"password").unwrap();
        let users = Users::from_reader(format!("alice:{hash}\nbob:{hash}\n").as_bytes()).unwrap();
        let limiter = AttemptLimiter::new(1, Duration::from_secs(60)).unwrap();
        assert!(!users.authenticate("alice", b"wrong", &limiter));
        assert!(!users.authenticate("alice", b"password", &limiter));
        assert!(users.authenticate("bob", b"password", &limiter));
        assert!(!users.authenticate("unknown", b"password", &limiter));
        assert!(!users.authenticate("another", b"password", &limiter));
        assert_eq!(limiter.windows.lock().unwrap().len(), 3);
        limiter
            .windows
            .lock()
            .unwrap()
            .get_mut(&Some("alice".into()))
            .unwrap()
            .started -= Duration::from_secs(60);
        assert!(users.authenticate("alice", b"password", &limiter));
        assert!(AttemptLimiter::new(0, Duration::from_secs(1)).is_err());
        assert!(AttemptLimiter::new(1, Duration::ZERO).is_err());
    }

    #[test]
    fn concurrent_attempts_cannot_exceed_limit() {
        let limiter = AttemptLimiter::new(3, Duration::from_secs(60)).unwrap();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..20)
                .map(|_| scope.spawn(|| limiter.allow(Some("alice"))))
                .collect();
            assert_eq!(
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .filter(|allowed| *allowed)
                    .count(),
                3
            );
        });
    }

    #[test]
    fn handshake_rejects_plaintext() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut connection = crate::tls::Connection::plain(socket);
        assert!(authenticate_client(&mut connection, "alice", b"password").is_err());
        let hash = hash_password(b"password").unwrap();
        let users = Users::from_reader(format!("alice:{hash}\n").as_bytes()).unwrap();
        assert!(authenticate_server(&mut connection, &users, &AttemptLimiter::default()).is_err());
    }
}

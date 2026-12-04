use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, mpsc};
use zarlib::tls;

const MAX_TRANSFERS: usize = 2;

struct Session {
    username: String,
    operation: &'static str,
    sender: mpsc::SyncSender<Connection>,
}

#[derive(Default)]
pub struct Registry {
    sessions: Mutex<HashMap<String, Session>>,
}

pub struct Transfer<'a> {
    registry: &'a Registry,
    pub id: String,
    pub receiver: mpsc::Receiver<Connection>,
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        if let Ok(mut sessions) = self.registry.sessions.lock() {
            sessions.remove(&self.id);
        }
    }
}

impl Registry {
    pub fn register(&self, username: &str, operation: &'static str) -> io::Result<Transfer<'_>> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| io::Error::other("transfer registry unavailable"))?;
        if sessions.len() >= MAX_TRANSFERS {
            return Err(io::Error::other("transfer limit exceeded"));
        }
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
        let id = random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if sessions.contains_key(&id) {
            return Err(io::Error::other("transfer ID collision"));
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        sessions.insert(
            id.clone(),
            Session {
                username: username.to_owned(),
                operation,
                sender,
            },
        );
        Ok(Transfer {
            registry: self,
            id,
            receiver,
        })
    }

    pub fn sender(
        &self,
        username: &str,
        id: &str,
        operation: &str,
    ) -> Option<mpsc::SyncSender<Connection>> {
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let sessions = self.sessions.lock().ok()?;
        let session = sessions.get(id)?;
        (session.username == username && session.operation == operation)
            .then(|| session.sender.clone())
    }
}

struct Shared {
    connection: Mutex<tls::Connection>,
    done: Option<mpsc::SyncSender<()>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Some(done) = &self.done {
            let _ = done.try_send(());
        }
    }
}

#[derive(Clone)]
pub struct Connection(Arc<Shared>);

impl Connection {
    pub fn new(connection: tls::Connection, done: Option<mpsc::SyncSender<()>>) -> Self {
        Self(Arc::new(Shared {
            connection: Mutex::new(connection),
            done,
        }))
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0
            .connection
            .lock()
            .map_err(|_| io::Error::other("transfer connection unavailable"))?
            .read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0
            .connection
            .lock()
            .map_err(|_| io::Error::other("transfer connection unavailable"))?
            .write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0
            .connection
            .lock()
            .map_err(|_| io::Error::other("transfer connection unavailable"))?
            .flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_ids_are_bounded_user_owned_and_released() {
        let registry = Registry::default();
        let first = registry.register("alice", "download").unwrap();
        assert_eq!(first.id.len(), 32);
        assert!(registry.sender("alice", &first.id, "download").is_some());
        assert!(registry.sender("alice", &first.id, "upload").is_none());
        assert!(registry.sender("bob", &first.id, "download").is_none());
        assert!(registry.sender("alice", "invalid", "download").is_none());
        let second = registry.register("bob", "upload").unwrap();
        assert_ne!(first.id, second.id);
        assert!(registry.register("alice", "download").is_err());
        let id = first.id.clone();
        drop(first);
        assert!(registry.sender("alice", &id, "download").is_none());
        assert!(registry.register("alice", "download").is_ok());
    }
}

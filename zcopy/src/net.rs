//! Framed, optionally encrypted control channel shared by client and server.
//!
//! Every frame is a big-endian `u32` length followed by the payload. With a
//! password, payloads are AES-256-GCM encrypted with a key derived from the
//! password and a per-connection random salt; nonces are direction plus a
//! frame counter, so frames cannot be replayed, reordered or reflected.
//! Bulk archive bytes are sent raw between frames because the archives are
//! already encrypted by `zarlib` when a password is configured.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex};

use serde::{Deserialize, Serialize};
use zarlib::{ContentAead, decrypt_content, derive_password_key, encrypt_content};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub const MAGIC: [u8; 4] = *b"ZCP1";
pub const DEFAULT_PORT: u16 = 7878;
const MAX_FRAME: usize = 1 << 30;
const MAX_UNCOMPRESSED: u64 = 8 << 30;
const AAD: &[u8] = b"zcopy-frame-v1";
pub const DIR_CLIENT_TO_SERVER: u8 = 0;
pub const DIR_SERVER_TO_CLIENT: u8 = 1;

pub enum Duplex {
    Plain(TcpStream),
    Tls(Arc<SharedTls>),
}

pub struct SharedTls {
    connection: Mutex<zarlib::tls::Connection>,
    writers: Mutex<usize>,
    writers_done: Condvar,
}

struct WritePriority(Arc<SharedTls>);

impl Drop for WritePriority {
    fn drop(&mut self) {
        if let Ok(mut writers) = self.0.writers.lock() {
            *writers -= 1;
            self.0.writers_done.notify_all();
        }
    }
}

impl Duplex {
    pub fn tls(connection: zarlib::tls::Connection) -> Self {
        Self::Tls(Arc::new(SharedTls {
            connection: Mutex::new(connection),
            writers: Mutex::new(0),
            writers_done: Condvar::new(),
        }))
    }

    fn write_priority(&self) -> io::Result<Option<WritePriority>> {
        match self {
            Self::Plain(_) => Ok(None),
            Self::Tls(shared) => {
                *shared
                    .writers
                    .lock()
                    .map_err(|_| io::Error::other("TLS writer lock poisoned"))? += 1;
                Ok(Some(WritePriority(Arc::clone(shared))))
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Plain(socket) => Ok(Self::Plain(socket.try_clone()?)),
            Self::Tls(connection) => Ok(Self::Tls(Arc::clone(connection))),
        }
    }
}

impl Read for Duplex {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(socket) => socket.read(buffer),
            Self::Tls(shared) => loop {
                let writers = shared
                    .writers
                    .lock()
                    .map_err(|_| io::Error::other("TLS writer lock poisoned"))?;
                drop(
                    shared
                        .writers_done
                        .wait_while(writers, |writers| *writers != 0)
                        .map_err(|_| io::Error::other("TLS writer lock poisoned"))?,
                );
                let result = shared
                    .connection
                    .lock()
                    .map_err(|_| io::Error::other("TLS connection lock poisoned"))?
                    .read(buffer);
                match result {
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    result => return result,
                }
            },
        }
    }
}

impl Write for Duplex {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(socket) => socket.write(buffer),
            Self::Tls(shared) => {
                let shared = Arc::clone(shared);
                let _priority = self.write_priority()?;
                shared
                    .connection
                    .lock()
                    .map_err(|_| io::Error::other("TLS connection lock poisoned"))?
                    .write(buffer)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(socket) => socket.flush(),
            Self::Tls(shared) => {
                let shared = Arc::clone(shared);
                let _priority = self.write_priority()?;
                shared
                    .connection
                    .lock()
                    .map_err(|_| io::Error::other("TLS connection lock poisoned"))?
                    .flush()
            }
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Msg {
    /// Proves knowledge of the password (decryptable first frame).
    Auth,
    /// Server settings followed by a compressed manifest frame.
    Manifest {
        entries: u64,
        aead: String,
        level: i32,
        /// Authenticated clients already connected (not counting this one).
        active_clients: u32,
        /// Whether the server applies permissions/ownership sent by clients.
        metadata: bool,
    },
    /// The client's answer to the manifest: continue or hang up.
    Proceed {
        go: bool,
        /// Absolute path of the folder the client is sending (for server logs).
        #[serde(default)]
        source: String,
        /// Keep the received archive packed instead of extracting it.
        #[serde(default)]
        pack: bool,
    },
    /// Followed by a compressed item-list frame and `bytes` raw archive bytes.
    Batch {
        bytes: u64,
        files: u64,
        /// The archive carries permissions/ownership to apply.
        #[serde(default)]
        metadata: bool,
    },
    Ack {
        ok: bool,
        message: String,
        files: u64,
    },
    Done,
}

pub fn derive_key(password: &[u8], salt: &[u8; 16]) -> Res<[u8; 32]> {
    derive_password_key(password, salt, 65_536, 2, 1).map_err(|error| error.to_string().into())
}

fn nonce(direction: u8, counter: u64) -> [u8; 12] {
    let mut value = [0; 12];
    value[0] = direction;
    value[4..].copy_from_slice(&counter.to_be_bytes());
    value
}

pub struct FrameWriter<W: Write> {
    inner: W,
    key: Option<[u8; 32]>,
    direction: u8,
    counter: u64,
}

impl<W: Write> FrameWriter<W> {
    pub fn new(inner: W, key: Option<[u8; 32]>, direction: u8) -> Self {
        Self {
            inner,
            key,
            direction,
            counter: 0,
        }
    }

    pub fn send(&mut self, payload: &[u8]) -> Res<()> {
        let body = match &self.key {
            Some(key) => encrypt_content(
                ContentAead::Aes256Gcm,
                key,
                &nonce(self.direction, self.counter),
                AAD,
                payload,
            )
            .map_err(|error| error.to_string())?,
            None => payload.to_vec(),
        };
        self.counter += 1;
        if body.len() > MAX_FRAME {
            return Err("frame too large".into());
        }
        self.inner.write_all(&(body.len() as u32).to_be_bytes())?;
        self.inner.write_all(&body)?;
        self.inner.flush()?;
        Ok(())
    }

    pub fn send_msg(&mut self, message: &Msg) -> Res<()> {
        self.send(&serde_json::to_vec(message)?)
    }

    /// Sends zstd-compressed JSON of `value` as one frame.
    pub fn send_compressed<T: Serialize>(&mut self, value: &T, level: i32) -> Res<()> {
        let json = serde_json::to_vec(value)?;
        self.send(&zstd::encode_all(&json[..], level)?)
    }
}

impl FrameWriter<Duplex> {
    /// Streams `length` bytes, reporting each chunk written to the socket.
    pub fn send_raw(
        &mut self,
        source: &mut impl Read,
        length: u64,
        on_chunk: &mut dyn FnMut(u64),
    ) -> Res<()> {
        let _priority = self.inner.write_priority()?;
        let mut buffer = vec![0; 256 * 1024];
        let mut remaining = length;
        while remaining > 0 {
            let want = remaining.min(buffer.len() as u64) as usize;
            let read = source.read(&mut buffer[..want])?;
            if read == 0 {
                return Err("file shrank while sending".into());
            }
            self.inner.write_all(&buffer[..read])?;
            remaining -= read as u64;
            on_chunk(read as u64);
        }
        self.inner.flush()?;
        Ok(())
    }
}

pub struct FrameReader<R: Read> {
    inner: R,
    key: Option<[u8; 32]>,
    direction: u8,
    counter: u64,
}

impl<R: Read> FrameReader<R> {
    pub fn new(inner: R, key: Option<[u8; 32]>, direction: u8) -> Self {
        Self {
            inner,
            key,
            direction,
            counter: 0,
        }
    }

    pub fn recv(&mut self) -> Res<Vec<u8>> {
        let mut length = [0; 4];
        self.inner.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        if length > MAX_FRAME {
            return Err("frame too large".into());
        }
        let mut body = vec![0; length];
        self.inner.read_exact(&mut body)?;
        let counter = self.counter;
        self.counter += 1;
        match &self.key {
            Some(key) => decrypt_content(
                ContentAead::Aes256Gcm,
                key,
                &nonce(self.direction, counter),
                AAD,
                &body,
            )
            .map_err(|_| "authentication failed (wrong password or tampered data)".into()),
            None => Ok(body),
        }
    }

    pub fn recv_msg(&mut self) -> Res<Msg> {
        Ok(serde_json::from_slice(&self.recv()?)?)
    }

    pub fn recv_compressed<T: for<'de> Deserialize<'de>>(&mut self) -> Res<T> {
        let packed = self.recv()?;
        let decoder = zstd::stream::Decoder::new(&packed[..])?;
        let mut json = Vec::new();
        decoder.take(MAX_UNCOMPRESSED).read_to_end(&mut json)?;
        Ok(serde_json::from_slice(&json)?)
    }

    pub fn recv_raw(&mut self, destination: &mut impl Write, length: u64) -> Res<()> {
        let copied = io::copy(&mut (&mut self.inner).take(length), destination)?;
        if copied != length {
            return Err("connection closed during transfer".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_frames_round_trip_and_reject_wrong_direction() {
        let key = Some([5; 32]);
        let mut wire = Vec::new();
        {
            let mut writer = FrameWriter::new(&mut wire, key, DIR_CLIENT_TO_SERVER);
            writer.send_msg(&Msg::Auth).unwrap();
            writer.send(b"hello").unwrap();
        }
        assert!(!wire.windows(5).any(|window| window == b"hello"));
        let mut reader = FrameReader::new(&wire[..], key, DIR_CLIENT_TO_SERVER);
        assert!(matches!(reader.recv_msg().unwrap(), Msg::Auth));
        assert_eq!(reader.recv().unwrap(), b"hello");

        let mut reflected = FrameReader::new(&wire[..], key, DIR_SERVER_TO_CLIENT);
        assert!(reflected.recv().is_err());
        let mut wrong_key = FrameReader::new(&wire[..], Some([6; 32]), DIR_CLIENT_TO_SERVER);
        assert!(wrong_key.recv().is_err());
    }

    #[test]
    fn proceed_without_pack_field_defaults_to_unpack_mode() {
        let message: Msg =
            serde_json::from_str(r#"{"type":"proceed","go":true,"source":"/data/source"}"#)
                .unwrap();
        assert!(matches!(message, Msg::Proceed { pack: false, .. }));
    }

    #[test]
    fn compressed_frames_round_trip() {
        let mut wire = Vec::new();
        FrameWriter::new(&mut wire, None, 0)
            .send_compressed(&vec![("a".to_owned(), 1u64)], 3)
            .unwrap();
        let mut reader = FrameReader::new(&wire[..], None, 0);
        let items: Vec<(String, u64)> = reader.recv_compressed().unwrap();
        assert_eq!(items, vec![("a".to_owned(), 1)]);
    }
}

#![allow(clippy::duplicate_mod)]

use std::io::{self, Cursor, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::thread;

use clap::Parser;
use zarlib::auth;
use zarlib::operations::{
    COMPRESSED_STREAM_BLOCK_SIZE, CompressedStream, EncodingOptions, StreamBlockId, StreamInput,
    StreamRecoveryOptions, create_archive_from_readers, receive_recoverable_stream,
    send_recoverable_stream,
};
use zarlib::tls;

#[allow(dead_code)]
#[path = "../examples/streaming_client.rs"]
mod client;
#[allow(dead_code)]
#[path = "../examples/streaming_server.rs"]
mod server;
#[allow(dead_code)]
#[path = "../examples/streaming_tree_client.rs"]
mod tree_client;

fn archive(path: &Path, entries: &[(&str, &[u8])]) {
    let mut readers: Vec<_> = entries.iter().map(|(_, data)| Cursor::new(*data)).collect();
    let mut inputs: Vec<_> = entries
        .iter()
        .zip(readers.iter_mut())
        .map(|((path, _), reader)| StreamInput { path, reader })
        .collect();
    let mut file = std::fs::File::create(path).unwrap();
    create_archive_from_readers(&mut file, &mut inputs, EncodingOptions::default(), None).unwrap();
}

fn compressed_response(bytes: &[u8]) -> Vec<u8> {
    let mut stream = CompressedStream::new(Vec::new());
    stream.write_all(bytes).unwrap();
    stream.finish().unwrap()
}

#[derive(Clone, Copy)]
enum RecoveryFault {
    PartialBlock,
    LostAcknowledgement,
}

struct FaultyRecoverySocket {
    socket: TcpStream,
    fault: Option<RecoveryFault>,
    magic_written: bool,
    partial_written: bool,
}

impl Read for FaultyRecoverySocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if matches!(self.fault, Some(RecoveryFault::LostAcknowledgement)) {
            let count = self.socket.read(buffer)?;
            if count > 0 {
                self.fault = None;
                self.socket.shutdown(Shutdown::Both)?;
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "lost acknowledgement",
                ));
            }
            return Ok(count);
        }
        self.socket.read(buffer)
    }
}

impl Write for FaultyRecoverySocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if matches!(self.fault, Some(RecoveryFault::PartialBlock)) && self.magic_written {
            if self.partial_written {
                self.fault = None;
                self.socket.shutdown(Shutdown::Both)?;
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "partial block",
                ));
            }
            self.partial_written = true;
            return self.socket.write(&bytes[..bytes.len().min(20)]);
        }
        let written = self.socket.write(bytes)?;
        self.magic_written = true;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn recovery_socket(socket: TcpStream, fault: Option<RecoveryFault>) -> FaultyRecoverySocket {
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    socket
        .set_write_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    FaultyRecoverySocket {
        socket,
        fault,
        magic_written: false,
        partial_written: false,
    }
}

fn exercise_recovery(fault: RecoveryFault, sender_accepts: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let payload: Vec<u8> = (0..COMPRESSED_STREAM_BLOCK_SIZE + 12345)
        .map(|index| (index % 251) as u8)
        .collect();
    let expected = payload.clone();
    let options = StreamRecoveryOptions {
        max_reconnects: 4,
        reconnect_delay: std::time::Duration::ZERO,
    };
    let (listener_sender, listener_receiver) = if sender_accepts {
        (Some(listener), None)
    } else {
        (None, Some(listener))
    };
    let receiver = thread::spawn(move || {
        let mut output = Vec::new();
        let mut connections = 0;
        receive_recoverable_stream(&mut output, options, || {
            connections += 1;
            let socket = match &listener_receiver {
                Some(listener) => listener.accept()?.0,
                None => TcpStream::connect(address)?,
            };
            Ok(recovery_socket(socket, None))
        })
        .unwrap();
        (output, connections)
    });
    let mut connections = 0;
    send_recoverable_stream(&mut Cursor::new(payload), options, || {
        connections += 1;
        let socket = match &listener_sender {
            Some(listener) => listener.accept()?.0,
            None => TcpStream::connect(address)?,
        };
        Ok(recovery_socket(socket, (connections == 1).then_some(fault)))
    })
    .unwrap();
    let (output, receiver_connections) = receiver.join().unwrap();
    assert_eq!(output, expected);
    assert_eq!(connections, 2);
    assert_eq!(receiver_connections, 2);
}

#[test]
fn recoverable_stream_retransmits_partial_blocks_both_directions() {
    exercise_recovery(RecoveryFault::PartialBlock, false);
    exercise_recovery(RecoveryFault::PartialBlock, true);
}

#[test]
fn recoverable_stream_deduplicates_lost_acknowledgements_both_directions() {
    exercise_recovery(RecoveryFault::LostAcknowledgement, false);
    exercise_recovery(RecoveryFault::LostAcknowledgement, true);
}

#[test]
fn recoverable_stream_stops_at_retry_limit() {
    let options = StreamRecoveryOptions {
        max_reconnects: 2,
        reconnect_delay: std::time::Duration::ZERO,
    };
    let mut attempts = 0;
    let result =
        send_recoverable_stream::<_, TcpStream>(&mut Cursor::new(b"data"), options, || {
            attempts += 1;
            Err(io::Error::new(io::ErrorKind::ConnectionRefused, "offline"))
        });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
    assert_eq!(attempts, 3);
}

#[test]
fn stream_block_ids_distinguish_directions_and_positions() {
    let first = StreamBlockId {
        stream_id: [1; 16],
        block_index: 0,
    };
    let next = StreamBlockId {
        stream_id: [1; 16],
        block_index: 1,
    };
    let other_direction = StreamBlockId {
        stream_id: [2; 16],
        block_index: 0,
    };
    assert_ne!(first, next);
    assert_ne!(first, other_direction);
}

#[test]
fn stream_block_ids_support_boundary_replay() {
    let mut writer = CompressedStream::new(Vec::new());
    writer.write_all(b"first").unwrap();
    writer.flush().unwrap();
    let first_id = writer.last_written_block().unwrap();
    let next_id = writer.next_write_block().unwrap();
    assert_eq!(next_id.stream_id, first_id.stream_id);
    assert_eq!(next_id.block_index, first_id.block_index + 1);
    writer.write_all(b"second").unwrap();
    writer.flush().unwrap();
    assert_eq!(writer.last_written_block(), Some(next_id));
    let wire = writer.finish().unwrap();
    let mut frames = wire.as_slice();
    let first =
        zarlib::BlockFrame::read_from(&mut frames, 2 * COMPRESSED_STREAM_BLOCK_SIZE).unwrap();
    let second =
        zarlib::BlockFrame::read_from(&mut frames, 2 * COMPRESSED_STREAM_BLOCK_SIZE).unwrap();
    let first_payload = first
        .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
        .unwrap();
    let second_payload = second
        .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
        .unwrap();
    assert_eq!(&first_payload[..16], &first_id.stream_id);
    assert_eq!(&second_payload[..16], &next_id.stream_id);
    assert_eq!(first.block_index, first_id.block_index);
    assert_eq!(second.block_index, next_id.block_index);
    let first_wire_len = first.encoded_size().unwrap();
    let mut reader = CompressedStream::new(wire.as_slice());
    let mut prefix = [0; 2];
    reader.read_exact(&mut prefix).unwrap();
    assert_eq!(&prefix, b"fi");
    assert_eq!(reader.last_read_block(), None);
    let mut suffix = [0; 3];
    reader.read_exact(&mut suffix).unwrap();
    assert_eq!(&suffix, b"rst");
    assert_eq!(reader.last_read_block(), Some(first_id));
    let mut resumed = CompressedStream::resume(&wire[first_wire_len..], None, Some(next_id));
    let mut output = Vec::new();
    resumed.read_to_end(&mut output).unwrap();
    assert_eq!(output, b"second");
    assert_eq!(resumed.last_read_block(), Some(next_id));
    let mut replay = CompressedStream::resume(Vec::new(), Some(next_id), None);
    replay.write_all(b"second").unwrap();
    assert_eq!(replay.finish().unwrap(), wire[first_wire_len..]);
    let mut independent = CompressedStream::new(Vec::new());
    independent.write_all(b"first").unwrap();
    independent.flush().unwrap();
    assert_ne!(
        independent.last_written_block().unwrap().stream_id,
        first_id.stream_id
    );
}

#[test]
fn stream_block_ids_reject_changed_direction_and_index_wrap() {
    let first_id = StreamBlockId {
        stream_id: [1; 16],
        block_index: 0,
    };
    let second_id = StreamBlockId {
        stream_id: [2; 16],
        block_index: 1,
    };
    let mut writer = CompressedStream::resume(Vec::new(), Some(first_id), None);
    writer.write_all(b"first").unwrap();
    let first = writer.finish().unwrap();
    let mut writer = CompressedStream::resume(first, Some(second_id), None);
    writer.write_all(b"second").unwrap();
    let wire = writer.finish().unwrap();
    let mut reader = CompressedStream::new(wire.as_slice());
    let mut first = [0; 5];
    reader.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"first");
    assert_eq!(
        reader.read(&mut [0; 32]).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        reader.read(&mut [0; 32]).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );

    let final_id = StreamBlockId {
        stream_id: [3; 16],
        block_index: u32::MAX,
    };
    let mut writer = CompressedStream::resume(Vec::new(), Some(final_id), None);
    writer.write_all(b"last").unwrap();
    writer.flush().unwrap();
    assert_eq!(writer.last_written_block(), Some(final_id));
    assert_eq!(writer.next_write_block(), None);
    assert!(writer.write_all(b"overflow").is_err());
}

#[test]
fn stream_block_id_survives_partial_write_failure() {
    struct BrokenWriter {
        written: usize,
    }
    impl Write for BrokenWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.written == 0 {
                self.written = bytes.len().min(2);
                Ok(self.written)
            } else {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "disconnected"))
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = CompressedStream::new(BrokenWriter { written: 0 });
    writer.write_all(b"replay me").unwrap();
    assert!(writer.flush().is_err());
    let id = writer.next_write_block().unwrap();
    assert_eq!(writer.last_written_block(), None);
    assert_eq!(
        writer.flush().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    let mut replay = CompressedStream::resume(Vec::new(), Some(id), None);
    replay.write_all(b"replay me").unwrap();
    replay.flush().unwrap();
    assert_eq!(replay.last_written_block(), Some(id));
}

#[test]
fn forced_compressed_block_roundtrips_small_data() {
    let frame = zarlib::BlockFrame::from_uncompressed_compressed(0, b"x", 3).unwrap();
    assert_eq!(frame.flags, 0);
    assert_eq!(frame.uncompressed_at_most(1).unwrap(), b"x");
    let mut encoded = Vec::new();
    frame.write_to(&mut encoded).unwrap();
    let decoded = zarlib::BlockFrame::read_from(&mut encoded.as_slice(), 1024).unwrap();
    assert_eq!(decoded.uncompressed_at_most(1).unwrap(), b"x");
}

#[test]
fn compressed_stream_combines_writes_and_splits_large_data() {
    let mut writer = CompressedStream::new(Vec::new());
    writer.write_all(b"first").unwrap();
    writer.write_all(b"second").unwrap();
    let large = vec![b'x'; COMPRESSED_STREAM_BLOCK_SIZE + 9];
    writer.write_all(&large).unwrap();
    let wire = writer.finish().unwrap();
    assert!(wire.len() < large.len() / 10);
    let mut frames = wire.as_slice();
    let first =
        zarlib::BlockFrame::read_from(&mut frames, 2 * COMPRESSED_STREAM_BLOCK_SIZE).unwrap();
    let second =
        zarlib::BlockFrame::read_from(&mut frames, 2 * COMPRESSED_STREAM_BLOCK_SIZE).unwrap();
    assert!(frames.is_empty());
    let first_data = first
        .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
        .unwrap();
    assert_eq!(&first_data[16..27], b"firstsecond");
    assert_eq!(first_data.len(), COMPRESSED_STREAM_BLOCK_SIZE + 16);
    assert_eq!(
        second
            .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
            .unwrap()
            .len(),
        36
    );
    let mut result = Vec::new();
    CompressedStream::new(wire.as_slice())
        .read_to_end(&mut result)
        .unwrap();
    assert_eq!(&result[..11], b"firstsecond");
    assert_eq!(&result[11..], large);
}

#[test]
fn compressed_stream_rejects_invalid_frames() {
    let mut invalid_frames = Vec::new();
    for frame in [
        zarlib::BlockFrame::from_stored(0, b"plain").unwrap(),
        zarlib::BlockFrame::from_uncompressed_compressed(1, b"wrong index", 3).unwrap(),
        zarlib::BlockFrame::from_uncompressed_compressed(0, b"", 3).unwrap(),
        zarlib::BlockFrame::from_uncompressed_compressed(
            0,
            &vec![0; COMPRESSED_STREAM_BLOCK_SIZE + 17],
            3,
        )
        .unwrap(),
    ] {
        let mut bytes = Vec::new();
        frame.write_to(&mut bytes).unwrap();
        invalid_frames.push(bytes);
    }
    let mut corrupt = compressed_response(b"checksum");
    *corrupt.last_mut().unwrap() ^= 1;
    invalid_frames.push(corrupt);
    let mut truncated = compressed_response(b"truncated");
    truncated.pop();
    invalid_frames.push(truncated);
    let mut oversized = ((2 * COMPRESSED_STREAM_BLOCK_SIZE + 1) as u32)
        .to_le_bytes()
        .to_vec();
    oversized.extend_from_slice(&[0; 8]);
    invalid_frames.push(oversized);
    for bytes in invalid_frames {
        let error = CompressedStream::new(bytes.as_slice())
            .read_to_end(&mut Vec::new())
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}

#[test]
fn compressed_stream_transfers_data_in_both_directions() {
    struct CountedSocket {
        socket: TcpStream,
        written: usize,
    }
    impl Read for CountedSocket {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.socket.read(buffer)
        }
    }
    impl Write for CountedSocket {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            let written = self.socket.write(buffer)?;
            self.written += written;
            Ok(written)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.socket.flush()
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let length = 2 * COMPRESSED_STREAM_BLOCK_SIZE + 13;
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut stream = CompressedStream::new(CountedSocket { socket, written: 0 });
        let mut received = vec![0; length];
        stream.read_exact(&mut received).unwrap();
        assert!(received.iter().all(|byte| *byte == b'c'));
        let received_id = stream.last_read_block().unwrap();
        stream.write_all(&vec![b's'; length]).unwrap();
        stream.flush().unwrap();
        let sent_id = stream.last_written_block().unwrap();
        (stream.finish().unwrap().written, received_id, sent_id)
    });
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut stream = CompressedStream::new(CountedSocket { socket, written: 0 });
    stream.write_all(&vec![b'c'; length]).unwrap();
    stream.flush().unwrap();
    let sent_id = stream.last_written_block().unwrap();
    let mut received = vec![0; length];
    stream.read_exact(&mut received).unwrap();
    assert!(received.iter().all(|byte| *byte == b's'));
    let received_id = stream.last_read_block().unwrap();
    assert!(stream.finish().unwrap().written < length / 10);
    let (server_bytes, server_received_id, server_sent_id) = server.join().unwrap();
    assert!(server_bytes < length / 10);
    assert_eq!(sent_id, server_received_id);
    assert_eq!(received_id, server_sent_id);
    assert_ne!(sent_id.stream_id, received_id.stream_id);
}

#[test]
fn file_mode_compresses_payload_and_accepts_legacy_servers() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    let contents = vec![b'x'; 2 * COMPRESSED_STREAM_BLOCK_SIZE + 1];
    std::fs::write(&source, &contents).unwrap();
    let mut wire = Vec::new();
    server::send_file(&mut std::fs::File::open(&source).unwrap(), &mut wire).unwrap();
    assert_eq!(&wire[..8], b"ZARFIL05");
    assert!(wire.len() < contents.len() / 10);
    let output = directory.path().join("compressed");
    tree_client::receive(&mut wire.as_slice(), "archive", &output).unwrap();
    assert_eq!(std::fs::read(output).unwrap(), contents);
    let mut legacy = (contents.len() as u64).to_be_bytes().to_vec();
    legacy.extend_from_slice(&contents);
    let output = directory.path().join("legacy");
    tree_client::receive(&mut legacy.as_slice(), "archive", &output).unwrap();
    assert_eq!(std::fs::read(output).unwrap(), contents);
    let mut legacy_compressed = CompressedStream::new_legacy(b"ZARFIL04".to_vec());
    legacy_compressed
        .write_all(&(contents.len() as u64).to_be_bytes())
        .unwrap();
    legacy_compressed.write_all(&contents).unwrap();
    let legacy_compressed = legacy_compressed.finish().unwrap();
    let output = directory.path().join("legacy-compressed");
    tree_client::receive(&mut legacy_compressed.as_slice(), "archive", &output).unwrap();
    assert_eq!(std::fs::read(output).unwrap(), contents);
}

fn tls_credentials(directory: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert_path = directory.join("cert.pem");
    let key_path = directory.join("key.pem");
    std::fs::write(&cert_path, certificate.cert.pem()).unwrap();
    std::fs::write(&key_path, certificate.signing_key.serialize_pem()).unwrap();
    (cert_path, key_path)
}

#[test]
fn tls_config_rejects_missing_credentials_and_redacts_debug() {
    let directory = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(directory.path());
    let empty = directory.path().join("empty.pem");
    std::fs::write(&empty, b"").unwrap();

    assert!(tls::client_config(&empty).is_err());
    assert!(tls::server_config(&cert, &empty).is_err());
    assert!(tls::server_config(&empty, &key).is_err());
    assert_eq!(
        format!("{:?}", tls::server_config(&cert, &key).unwrap()),
        "ServerConfig { .. }"
    );
    assert_eq!(
        format!("{:?}", tls::client_config(&cert).unwrap()),
        "ClientConfig { .. }"
    );
}

fn tls_server(
    root: &Path,
    config: tls::ServerConfig,
) -> (std::net::SocketAddr, thread::JoinHandle<Result<(), String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let root = root.canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        socket
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut connection = tls::server(socket, config).map_err(|error| error.to_string())?;
        server::serve_directory_request(&mut connection, &root, None)
            .map_err(|error| error.to_string())
    });
    (address, server)
}

#[test]
fn transfers_selected_files_over_tls() {
    let root = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    archive(
        &root.path().join("files.zar"),
        &[("data.txt", b"secret contents")],
    );
    let (address, server) = tls_server(root.path(), tls::server_config(&cert, &key).unwrap());
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    socket
        .set_write_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut connection =
        tls::client(socket, tls::client_config(&cert).unwrap(), "localhost").unwrap();
    let output = tempfile::tempdir().unwrap();
    client::request_files(
        &mut connection,
        "files.zar",
        output.path(),
        &["*".into()],
        false,
        None,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(output.path().join("data.txt")).unwrap(),
        b"secret contents"
    );
    server.join().unwrap().unwrap();
}

#[test]
fn rejects_malformed_tls_authentication_frames() {
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let hash = auth::hash_password(b"password").unwrap();
    for header in [
        b"ZARAUT01\0\0\0\x01".as_slice(),
        b"ZARAUT01\0\x01\x01\x01".as_slice(),
        b"ZARREQ03\0\x01\0\x01".as_slice(),
    ] {
        let users = auth::Users::from_reader(format!("alice:{hash}\n").as_bytes()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = tls::server_config(&cert, &key).unwrap();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut socket = tls::server(socket, config).unwrap();
            assert!(
                auth::authenticate_server(&mut socket, &users, &auth::AttemptLimiter::default())
                    .is_err()
            );
        });
        let socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut connection =
            tls::client(socket, tls::client_config(&cert).unwrap(), "localhost").unwrap();
        connection.write_all(header).unwrap();
        connection.flush().unwrap();
        server.join().unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let config = tls::server_config(&cert, &key).unwrap();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut socket = tls::server(socket, config).unwrap();
        let mut request = [0; 25];
        socket.read_exact(&mut request).unwrap();
        socket.write_all(&[0; 9]).unwrap();
        socket.flush().unwrap();
    });
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut connection =
        tls::client(socket, tls::client_config(&cert).unwrap(), "localhost").unwrap();
    assert!(auth::authenticate_client(&mut connection, "alice", b"password").is_err());
    server.join().unwrap();
}

#[test]
fn authenticated_directory_requests_require_valid_credentials() {
    let root = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let password_file = credentials.path().join("password");
    let hash = auth::hash_password(b"correct password").unwrap();
    archive(
        &root.path().join("files.zar"),
        &[("data.txt", b"protected")],
    );
    for (username, password, success) in [
        ("alice", b"correct password".as_slice(), true),
        ("alice", b"wrong password".as_slice(), false),
        ("unknown", b"correct password".as_slice(), false),
    ] {
        std::fs::write(&password_file, password).unwrap();
        let users = auth::Users::from_reader(format!("alice:{hash}\n").as_bytes()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = tls::server_config(&cert, &key).unwrap();
        let root = root.path().canonicalize().unwrap();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut connection = tls::server(socket, config).unwrap();
            auth::authenticate_server(&mut connection, &users, &auth::AttemptLimiter::default())
                .map_err(|error| error.to_string())?;
            server::serve_directory_request(&mut connection, &root, None)
                .map_err(|error| error.to_string())
        });
        let client_auth = client::streaming_auth::ClientArgs {
            username: Some(username.to_owned()),
            password_file: Some(password_file.clone()),
        };
        let connection = client::connect(
            &address.to_string(),
            Some(&cert),
            Some("localhost"),
            &client_auth,
        );
        if success {
            let mut connection = connection.unwrap();
            assert_eq!(
                client::request_archives(&mut connection).unwrap(),
                ["files.zar"]
            );
            server.join().unwrap().unwrap();
        } else {
            assert!(connection.is_err());
            assert!(server.join().unwrap().is_err());
        }
    }
}

#[test]
fn authenticated_file_clients_receive_data() {
    let directory = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let password_file = credentials.path().join("password");
    std::fs::write(&password_file, b"correct password").unwrap();
    let hash = auth::hash_password(b"correct password").unwrap();
    let source = directory.path().join("source.zar");
    archive(&source, &[("data.txt", b"protected")]);
    for mode in ["legacy", "tree"] {
        let users = auth::Users::from_reader(format!("alice:{hash}\n").as_bytes()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = tls::server_config(&cert, &key).unwrap();
        let server_source = source.clone();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut connection = tls::server(socket, config).unwrap();
            auth::authenticate_server(&mut connection, &users, &auth::AttemptLimiter::default())
                .unwrap();
            server::send_file(
                &mut std::fs::File::open(server_source).unwrap(),
                &mut connection,
            )
            .unwrap();
        });
        let destination = directory.path().join(format!("{mode}.zar"));
        let common: Vec<std::ffi::OsString> = vec![
            "--tls-ca".into(),
            cert.as_os_str().to_owned(),
            "--tls-server-name".into(),
            "localhost".into(),
            "--username".into(),
            "alice".into(),
            "--password-file".into(),
            password_file.as_os_str().to_owned(),
        ];
        if mode == "legacy" {
            let mut args = vec![
                "streaming_client".into(),
                address.to_string().into(),
                destination.as_os_str().to_owned(),
                "received.zar".into(),
            ];
            args.extend(common);
            let mut output = Vec::new();
            client::legacy(
                client::LegacyArgs::try_parse_from(args).unwrap(),
                &mut output,
            )
            .unwrap();
            assert_eq!(output, std::fs::read(&source).unwrap());
        } else {
            let mut args = vec![
                "streaming_tree_client".into(),
                address.to_string().into(),
                "archive".into(),
                destination.as_os_str().to_owned(),
            ];
            args.extend(common);
            let args = tree_client::Args::try_parse_from(args).unwrap();
            let mut socket = tree_client::connect(&args).unwrap();
            tree_client::receive(&mut socket, "archive", &destination).unwrap();
            assert_eq!(
                std::fs::read(&destination).unwrap(),
                std::fs::read(&source).unwrap()
            );
        }
        server.join().unwrap();
    }
}

#[test]
fn client_authentication_requires_tls_and_complete_options() {
    for options in [
        vec!["--username", "alice"],
        vec!["--password-file", "password"],
        vec!["--username", "alice", "--password-file", "password"],
    ] {
        let mut selection = vec!["client", "localhost:8080", "--list"];
        selection.extend(options.clone());
        assert!(client::Args::try_parse_from(selection).is_err());
        let mut legacy = vec!["client", "localhost:8080", "out.zar", "file"];
        legacy.extend(options.clone());
        assert!(client::LegacyArgs::try_parse_from(legacy).is_err());
        let mut tree = vec!["client", "localhost:8080", "archive", "out.zar"];
        tree.extend(options);
        assert!(tree_client::Args::try_parse_from(tree).is_err());
    }
}

#[test]
fn tls_rejects_wrong_server_name_and_untrusted_certificate() {
    let root = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let other_credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let (other_cert, _) = tls_credentials(other_credentials.path());
    for (trusted_cert, server_name) in [(&cert, "wrong.example"), (&other_cert, "localhost")] {
        let (address, server) = tls_server(root.path(), tls::server_config(&cert, &key).unwrap());
        let socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        socket
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        assert!(
            tls::client(
                socket,
                tls::client_config(trusted_cert).unwrap(),
                server_name
            )
            .is_err()
        );
        assert!(server.join().unwrap().is_err());
    }
}

#[test]
fn transfers_archive_and_tree_over_tls() {
    let root = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let archive_path = root.path().join("files.zar");
    archive(&archive_path, &[("data.txt", b"file contents")]);
    for mode in ["archive", "tree"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = tls::server_config(&cert, &key).unwrap();
        let path = archive_path.clone();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut connection = tls::server(socket, config).unwrap();
            server::send_file(&mut std::fs::File::open(path).unwrap(), &mut connection).unwrap();
        });
        let socket = TcpStream::connect(address).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        socket
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut connection =
            tls::client(socket, tls::client_config(&cert).unwrap(), "localhost").unwrap();
        let output = tempfile::tempdir().unwrap();
        let destination = output.path().join(if mode == "archive" {
            "received.zar"
        } else {
            "tree"
        });
        tree_client::receive(&mut connection, mode, &destination).unwrap();
        server.join().unwrap();
        if mode == "archive" {
            assert_eq!(
                std::fs::read(destination).unwrap(),
                std::fs::read(&archive_path).unwrap()
            );
        } else {
            assert_eq!(
                std::fs::read(destination.join("data.txt")).unwrap(),
                b"file contents"
            );
        }
    }
}

#[test]
fn legacy_client_transfers_with_and_without_tls() {
    let directory = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let source = directory.path().join("source.txt");
    std::fs::write(&source, b"streamed contents").unwrap();
    for mode in ["plaintext", "tls", "wrong-name"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = (mode != "plaintext").then(|| tls::server_config(&cert, &key).unwrap());
        let source = source.clone();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut connection = match config {
                Some(config) => tls::server(socket, config).unwrap(),
                None => tls::Connection::plain(socket),
            };
            server::send_file(&mut std::fs::File::open(source).unwrap(), &mut connection)
                .map_err(|error| error.to_string())
        });
        let destination = directory.path().join(format!("{mode}.zar"));
        let mut arguments = vec![
            std::ffi::OsString::from("streaming_client"),
            address.to_string().into(),
            destination.as_os_str().to_owned(),
            "received.txt".into(),
        ];
        if mode != "plaintext" {
            arguments.extend([
                "--tls-ca".into(),
                cert.as_os_str().to_owned(),
                "--tls-server-name".into(),
                if mode == "tls" {
                    "localhost"
                } else {
                    "wrong.example"
                }
                .into(),
            ]);
        }
        let args = client::LegacyArgs::try_parse_from(arguments).unwrap();
        let mut output = Vec::new();
        let result = client::legacy(args, &mut output);
        let server_result = server.join().unwrap();
        if mode == "wrong-name" {
            assert!(result.is_err());
            assert!(server_result.is_err());
            assert!(!destination.exists());
            assert!(output.is_empty());
        } else {
            result.unwrap();
            server_result.unwrap();
            assert_eq!(output, b"streamed contents");
            assert!(destination.exists());
        }
    }
}

#[test]
fn tls_and_plaintext_modes_do_not_fall_back() {
    let root = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let (cert, key) = tls_credentials(credentials.path());
    let (address, server) = tls_server(root.path(), tls::server_config(&cert, &key).unwrap());
    let mut socket = TcpStream::connect(address).unwrap();
    socket.write_all(b"ZARREQ03").unwrap();
    socket.shutdown(Shutdown::Write).unwrap();
    assert!(server.join().unwrap().is_err());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.write_all(b"plaintext response").unwrap();
    });
    let socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    assert!(tls::client(socket, tls::client_config(&cert).unwrap(), "localhost").is_err());
    server.join().unwrap();
}

struct MeasuredSocket {
    socket: TcpStream,
    received: usize,
}

impl Read for MeasuredSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.socket.read(buf)?;
        self.received += count;
        Ok(count)
    }
}

impl Write for MeasuredSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn request(
    root: &Path,
    archive: &str,
    output: &Path,
    patterns: &[&str],
) -> (Result<(), String>, usize) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let root = root.canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        server::serve_directory_request(&mut socket, &root, None).map_err(|error| error.to_string())
    });
    let mut socket = MeasuredSocket {
        socket: TcpStream::connect(address).unwrap(),
        received: 0,
    };
    let patterns = patterns
        .iter()
        .map(|pattern| pattern.to_string())
        .collect::<Vec<_>>();
    let result = client::request_files(&mut socket, archive, output, &patterns, false, None)
        .map_err(|error| error.to_string());
    drop(socket.socket);
    let server_result = server.join().unwrap();
    if result.is_ok() {
        server_result.unwrap();
    }
    (result, socket.received)
}

#[test]
fn directory_protocol_combines_small_files_in_one_compressed_block() {
    struct Peer {
        request: Cursor<Vec<u8>>,
        response: Vec<u8>,
    }
    impl Read for Peer {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.request.read(buffer)
        }
    }
    impl Write for Peer {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.response.extend_from_slice(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let root = tempfile::tempdir().unwrap();
    archive(
        &root.path().join("files.zar"),
        &[("a.txt", b"first"), ("b.txt", b"second")],
    );
    let mut request = Vec::new();
    request.extend_from_slice(&9_u32.to_be_bytes());
    request.extend_from_slice(b"files.zar");
    request.extend_from_slice(&1_u32.to_be_bytes());
    request.extend_from_slice(&1_u32.to_be_bytes());
    request.extend_from_slice(b"*");
    let mut wire_request = b"ZARREQ05".to_vec();
    wire_request.extend_from_slice(&compressed_response(&request));
    let mut peer = Peer {
        request: Cursor::new(wire_request),
        response: Vec::new(),
    };
    server::serve_directory_request(&mut peer, &root.path().canonicalize().unwrap(), None).unwrap();
    let mut response = peer.response.as_slice();
    let frame =
        zarlib::BlockFrame::read_from(&mut response, 2 * COMPRESSED_STREAM_BLOCK_SIZE).unwrap();
    assert_eq!(frame.flags, 0);
    assert!(response.is_empty());
    let decoded = frame
        .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
        .unwrap();
    assert!(decoded.windows(5).any(|window| window == b"first"));
    assert!(decoded.windows(6).any(|window| window == b"second"));

    let mut legacy_request = CompressedStream::new_legacy(b"ZARREQ04".to_vec());
    legacy_request.write_all(&request).unwrap();
    let mut peer = Peer {
        request: Cursor::new(legacy_request.finish().unwrap()),
        response: Vec::new(),
    };
    server::serve_directory_request(&mut peer, &root.path().canonicalize().unwrap(), None).unwrap();
    let mut decoded = Vec::new();
    CompressedStream::new_legacy(peer.response.as_slice())
        .read_to_end(&mut decoded)
        .unwrap();
    assert!(decoded.windows(5).any(|window| window == b"first"));
    assert!(decoded.windows(6).any(|window| window == b"second"));
}

#[test]
fn selects_files_from_named_archives_without_transferring_others() {
    let root = tempfile::tempdir().unwrap();
    let large = vec![b'x'; 200_000];
    archive(
        &root.path().join("first.zar"),
        &[
            ("docs/a.txt", b"first"),
            ("docs/b.md", b"markdown"),
            ("large.bin", &large),
        ],
    );
    archive(
        &root.path().join("second.zar"),
        &[("docs/a.txt", b"second"), ("root.txt", b"root")],
    );
    let out = tempfile::tempdir().unwrap();
    let (result, bytes) = request(
        root.path(),
        "first.zar",
        out.path(),
        &["*.txt", "docs/*.md"],
    );
    result.unwrap();
    assert_eq!(
        std::fs::read(out.path().join("docs/a.txt")).unwrap(),
        b"first"
    );
    assert_eq!(
        std::fs::read(out.path().join("docs/b.md")).unwrap(),
        b"markdown"
    );
    assert!(!out.path().join("large.bin").exists());
    assert!(
        bytes < 1024,
        "unselected file was transferred: {bytes} bytes"
    );
    let out2 = tempfile::tempdir().unwrap();
    request(root.path(), "second.zar", out2.path(), &["*.txt"])
        .0
        .unwrap();
    assert_eq!(
        std::fs::read(out2.path().join("docs/a.txt")).unwrap(),
        b"second"
    );
    assert_eq!(
        std::fs::read(out2.path().join("root.txt")).unwrap(),
        b"root"
    );
}

#[test]
fn reports_invalid_selections_and_refuses_overwrites() {
    let root = tempfile::tempdir().unwrap();
    archive(&root.path().join("files.zar"), &[("data.txt", b"contents")]);
    let output = tempfile::tempdir().unwrap();
    for (name, pattern, expected) in [
        ("../files.zar", "*", "'..'"),
        ("missing.zar", "*", "server:"),
        ("files.zar", "[", "invalid filter"),
        ("files.zar", "*.missing", "no regular files"),
    ] {
        let error = request(root.path(), name, output.path(), &[pattern])
            .0
            .unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    std::fs::write(output.path().join("data.txt"), b"keep").unwrap();
    assert!(
        request(root.path(), "files.zar", output.path(), &["*"])
            .0
            .is_err()
    );
    assert_eq!(
        std::fs::read(output.path().join("data.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn serves_case_distinct_paths_without_renaming() {
    let root = tempfile::tempdir().unwrap();
    archive(
        &root.path().join("files.zar"),
        &[
            ("name.txt", b"one"),
            ("NAME.txt", b"two"),
            ("node", b"file"),
            ("NODE/child", b"nested"),
        ],
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        server::serve_directory_request(&mut socket, &path, None).unwrap();
    });
    let mut socket = TcpStream::connect(address).unwrap();
    socket.write_all(b"ZARREQ02").unwrap();
    socket.write_all(&9_u32.to_be_bytes()).unwrap();
    socket.write_all(b"files.zar").unwrap();
    socket.write_all(&1_u32.to_be_bytes()).unwrap();
    socket.write_all(&1_u32.to_be_bytes()).unwrap();
    socket.write_all(b"*").unwrap();
    let mut response = Vec::new();
    socket.read_to_end(&mut response).unwrap();
    server.join().unwrap();
    let mut response = Cursor::new(response);
    let mut status = [0];
    response.read_exact(&mut status).unwrap();
    assert_eq!(status, [0]);
    let read_u32 = |reader: &mut Cursor<Vec<u8>>| {
        let mut bytes = [0; 4];
        reader.read_exact(&mut bytes).unwrap();
        u32::from_be_bytes(bytes)
    };
    let read_u64 = |reader: &mut Cursor<Vec<u8>>| {
        let mut bytes = [0; 8];
        reader.read_exact(&mut bytes).unwrap();
        u64::from_be_bytes(bytes)
    };
    assert_eq!(read_u32(&mut response), 4);
    assert_eq!(read_u64(&mut response), 16);
    let mut files = std::collections::BTreeMap::new();
    for _ in 0..4 {
        let path_length = read_u32(&mut response) as usize;
        let mut path = vec![0; path_length];
        response.read_exact(&mut path).unwrap();
        let size = read_u64(&mut response) as usize;
        let mut contents = vec![0; size];
        response.read_exact(&mut contents).unwrap();
        files.insert(String::from_utf8(path).unwrap(), contents);
    }
    assert_eq!(files["name.txt"], b"one");
    assert_eq!(files["NAME.txt"], b"two");
    assert_eq!(files["node"], b"file");
    assert_eq!(files["NODE/child"], b"nested");
}

#[test]
fn selects_archive_names_and_patterns_case_sensitively() {
    let root = tempfile::tempdir().unwrap();
    archive(
        &root.path().join("Files.zar"),
        &[("NAME.txt", b"upper"), ("name.txt", b"lower")],
    );
    let output = tempfile::tempdir().unwrap();
    assert!(
        request(root.path(), "files.zar", output.path(), &["*"])
            .0
            .is_err()
    );
    request(root.path(), "Files.zar", output.path(), &["NAME.txt"])
        .0
        .unwrap();
    assert_eq!(
        std::fs::read(output.path().join("NAME.txt")).unwrap(),
        b"upper"
    );
}

#[test]
fn serves_large_files_without_buffering_them_in_memory() {
    let root = tempfile::tempdir().unwrap();
    let contents = vec![b'x'; 8 * 1024 * 1024 + 1];
    archive(&root.path().join("files.zar"), &[("large.bin", &contents)]);
    let output = tempfile::tempdir().unwrap();
    let (result, wire_bytes) = request(root.path(), "files.zar", output.path(), &["*"]);
    result.unwrap();
    assert!(wire_bytes < contents.len() / 10);
    assert_eq!(
        std::fs::read(output.path().join("large.bin")).unwrap(),
        contents
    );
}

#[test]
fn sends_first_file_before_preparing_the_next_and_reports_later_errors() {
    struct ServerPeer {
        request: Cursor<Vec<u8>>,
        response: Vec<u8>,
        archive: std::path::PathBuf,
        changed: bool,
    }
    impl Read for ServerPeer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.request.read(buf)
        }
    }
    impl Write for ServerPeer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.response.extend_from_slice(buf);
            if buf == b"first" && !self.changed {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&self.archive)?
                    .write_all(b"changed")?;
                self.changed = true;
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct ClientPeer(Cursor<Vec<u8>>);
    impl Read for ClientPeer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for ClientPeer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let root = tempfile::tempdir().unwrap();
    let archive_path = root.path().join("files.zar");
    archive(&archive_path, &[("a.txt", b"first"), ("b.txt", b"second")]);
    let mut request = b"ZARREQ03".to_vec();
    request.extend_from_slice(&9_u32.to_be_bytes());
    request.extend_from_slice(b"files.zar");
    request.extend_from_slice(&1_u32.to_be_bytes());
    request.extend_from_slice(&1_u32.to_be_bytes());
    request.extend_from_slice(b"*");
    let mut server_peer = ServerPeer {
        request: Cursor::new(request),
        response: Vec::new(),
        archive: archive_path,
        changed: false,
    };
    let error = server::serve_directory_request(
        &mut server_peer,
        &root.path().canonicalize().unwrap(),
        None,
    )
    .unwrap_err();
    assert!(server_peer.changed);
    assert!(error.to_string().contains("archive changed"));
    let output = tempfile::tempdir().unwrap();
    let error = client::request_files(
        &mut ClientPeer(Cursor::new(compressed_response(&server_peer.response))),
        "files.zar",
        output.path(),
        &["*".into()],
        false,
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("server: archive changed"));
    assert_eq!(
        std::fs::read(output.path().join("a.txt")).unwrap(),
        b"first"
    );
    assert!(!output.path().join("b.txt").exists());
}

#[cfg(unix)]
#[test]
fn rejects_archive_and_destination_symlink_escapes() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    archive(
        &outside.path().join("outside.zar"),
        &[("sub/file.txt", b"data")],
    );
    symlink(
        outside.path().join("outside.zar"),
        root.path().join("linked.zar"),
    )
    .unwrap();
    let output = tempfile::tempdir().unwrap();
    assert!(
        request(root.path(), "linked.zar", output.path(), &["*"])
            .0
            .unwrap_err()
            .contains("symlink")
    );
    std::fs::copy(
        outside.path().join("outside.zar"),
        root.path().join("files.zar"),
    )
    .unwrap();
    symlink(outside.path(), output.path().join("sub")).unwrap();
    assert!(
        request(root.path(), "files.zar", output.path(), &["*"])
            .0
            .is_err()
    );
    assert!(!outside.path().join("file.txt").exists());
}

#[test]
fn rejects_malformed_requests_and_responses() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        assert!(server::serve_directory_request(&mut socket, &root_path, None).is_err());
    });
    let mut socket = TcpStream::connect(address).unwrap();
    socket.write_all(b"ZARREQ01").unwrap();
    socket.write_all(&u32::MAX.to_be_bytes()).unwrap();
    socket.shutdown(Shutdown::Write).unwrap();
    let mut status = [0];
    socket.read_exact(&mut status).unwrap();
    assert_eq!(status, [1]);
    server.join().unwrap();

    let mut response = Cursor::new(vec![0, 0, 0, 0, 1]);
    response.get_mut().extend_from_slice(&0_u64.to_be_bytes());
    response.get_mut().push(0);
    response.get_mut().extend_from_slice(&9_u32.to_be_bytes());
    // A fake full-duplex peer is needed because the client writes a request before reading.
    struct Peer(Cursor<Vec<u8>>);
    impl Read for Peer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for Peer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    response.get_mut().extend_from_slice(b"../escape");
    response.get_mut().extend_from_slice(&0_u64.to_be_bytes());
    let output = tempfile::tempdir().unwrap();
    assert!(
        client::request_files(
            &mut Peer(Cursor::new(compressed_response(response.get_ref()))),
            "files.zar",
            output.path(),
            &["*".into()],
            false,
            None,
        )
        .is_err()
    );
    let mut truncated = vec![0, 0, 0, 0, 1];
    truncated.extend_from_slice(&5_u64.to_be_bytes());
    truncated.push(0);
    truncated.extend_from_slice(&8_u32.to_be_bytes());
    truncated.extend_from_slice(b"file.txt");
    truncated.extend_from_slice(&5_u64.to_be_bytes());
    truncated.extend_from_slice(b"abc");
    let error = client::request_files(
        &mut Peer(Cursor::new(compressed_response(&truncated))),
        "files.zar",
        output.path(),
        &["*".into()],
        false,
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("incomplete transfer"));

    let mut invalid_total = vec![0, 0, 0, 0, 1];
    invalid_total.extend_from_slice(&2_u64.to_be_bytes());
    invalid_total.push(0);
    invalid_total.extend_from_slice(&8_u32.to_be_bytes());
    invalid_total.extend_from_slice(b"file.txt");
    invalid_total.extend_from_slice(&5_u64.to_be_bytes());
    let error = client::request_files(
        &mut Peer(Cursor::new(compressed_response(&invalid_total))),
        "files.zar",
        output.path(),
        &["*".into()],
        false,
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("declared total"));
}

#[test]
fn lists_only_regular_archives_in_the_server_directory() {
    let root = tempfile::tempdir().unwrap();
    archive(&root.path().join("b.ZAR"), &[("b", b"b")]);
    archive(&root.path().join("a.zar"), &[("a", b"a")]);
    std::fs::write(root.path().join("not-zar.txt"), b"ignored").unwrap();
    std::fs::create_dir(root.path().join("directory.zar")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path().join("a.zar"), root.path().join("link.zar")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut log = Vec::new();
        server::serve_directory_request(&mut socket, &path, Some(&mut log)).unwrap();
        String::from_utf8(log).unwrap()
    });
    let mut socket = TcpStream::connect(address).unwrap();
    assert_eq!(
        client::request_archives(&mut socket).unwrap(),
        ["a.zar", "b.ZAR"]
    );
    assert!(server.join().unwrap().contains("Request: list archives"));
}

#[test]
fn logs_selected_archive_and_patterns() {
    let root = tempfile::tempdir().unwrap();
    archive(&root.path().join("files.zar"), &[("data.txt", b"data")]);
    let output = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut log = Vec::new();
        server::serve_directory_request(&mut socket, &path, Some(&mut log)).unwrap();
        String::from_utf8(log).unwrap()
    });
    let mut socket = TcpStream::connect(address).unwrap();
    client::request_files(
        &mut socket,
        "files.zar",
        output.path(),
        &["*.txt".into()],
        false,
        None,
    )
    .unwrap();
    let log = server.join().unwrap();
    assert!(log.contains("files.zar") && log.contains("*.txt"));
}

#[test]
fn accepts_legacy_directory_request_framing() {
    let root = tempfile::tempdir().unwrap();
    archive(&root.path().join("files.zar"), &[("data.txt", b"data")]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        server::serve_directory_request(&mut socket, &path, None).unwrap();
    });
    let mut socket = TcpStream::connect(address).unwrap();
    socket.write_all(b"ZARREQ01").unwrap();
    socket.write_all(&9_u32.to_be_bytes()).unwrap();
    socket.write_all(b"files.zar").unwrap();
    socket.write_all(&1_u32.to_be_bytes()).unwrap();
    socket.write_all(&1_u32.to_be_bytes()).unwrap();
    socket.write_all(b"*").unwrap();
    let mut response = Vec::new();
    socket.read_to_end(&mut response).unwrap();
    let mut expected = vec![0];
    expected.extend_from_slice(&1_u32.to_be_bytes());
    expected.extend_from_slice(&8_u32.to_be_bytes());
    expected.extend_from_slice(b"data.txt");
    expected.extend_from_slice(&4_u64.to_be_bytes());
    expected.extend_from_slice(b"data");
    assert_eq!(response, expected);
    server.join().unwrap();
}

#[test]
fn force_overwrites_regular_files_and_progress_can_be_disabled() {
    let root = tempfile::tempdir().unwrap();
    archive(
        &root.path().join("files.zar"),
        &[("data.txt", b"new contents")],
    );
    let output = tempfile::tempdir().unwrap();
    std::fs::write(output.path().join("data.txt"), b"old contents").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        server::serve_directory_request(&mut socket, &path, None).unwrap();
    });
    let mut socket = TcpStream::connect(address).unwrap();
    let progress = indicatif::ProgressBar::hidden();
    client::request_files(
        &mut socket,
        "files.zar",
        output.path(),
        &["*".into()],
        true,
        Some(&progress),
    )
    .unwrap();
    server.join().unwrap();
    assert_eq!(
        std::fs::read(output.path().join("data.txt")).unwrap(),
        b"new contents"
    );
    assert_eq!(progress.length(), Some(12));
    assert_eq!(progress.position(), 12);
    assert!(progress.is_finished());
}

#[cfg(unix)]
#[test]
fn force_does_not_follow_output_symlinks() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    archive(&root.path().join("files.zar"), &[("data.txt", b"new")]);
    let output = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("data.txt"), b"keep").unwrap();
    symlink(
        outside.path().join("data.txt"),
        output.path().join("data.txt"),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = root.path().canonicalize().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = server::serve_directory_request(&mut socket, &path, None);
    });
    let mut socket = TcpStream::connect(address).unwrap();
    assert!(
        client::request_files(
            &mut socket,
            "files.zar",
            output.path(),
            &["*".into()],
            true,
            None
        )
        .is_err()
    );
    drop(socket);
    server.join().unwrap();
    assert_eq!(
        std::fs::read(outside.path().join("data.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn updates_progress_during_a_transfer() {
    struct SlowPeer {
        response: Cursor<Vec<u8>>,
        progress: indicatif::ProgressBar,
        first_block_end: u64,
    }
    impl Read for SlowPeer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.response.position() == self.first_block_end {
                assert_eq!(self.progress.position(), 1);
            }
            self.response.read(buf)
        }
    }
    impl Write for SlowPeer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut response = vec![0, 0, 0, 0, 1];
    response.extend_from_slice(&2_u64.to_be_bytes());
    response.push(0);
    response.extend_from_slice(&8_u32.to_be_bytes());
    response.extend_from_slice(b"file.txt");
    response.extend_from_slice(&2_u64.to_be_bytes());
    response.extend_from_slice(b"xy");
    let mut stream = CompressedStream::new(Vec::new());
    stream.write_all(&response[..35]).unwrap();
    stream.flush().unwrap();
    let next = stream.next_write_block().unwrap();
    let first = stream.finish().unwrap();
    let first_block_end = first.len() as u64;
    let mut stream = CompressedStream::resume(first, Some(next), None);
    stream.write_all(&response[35..]).unwrap();
    let wire = stream.finish().unwrap();
    let progress = indicatif::ProgressBar::hidden();
    let mut peer = SlowPeer {
        response: Cursor::new(wire),
        progress: progress.clone(),
        first_block_end,
    };
    let output = tempfile::tempdir().unwrap();
    client::request_files(
        &mut peer,
        "files.zar",
        output.path(),
        &["*".into()],
        false,
        Some(&progress),
    )
    .unwrap();
    assert_eq!(progress.length(), Some(2));
    assert_eq!(progress.position(), 2);
    assert!(progress.is_finished());
}

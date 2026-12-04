use super::{COMPRESSED_STREAM_BLOCK_SIZE, EncodingOptions, StreamBlockId};
use crate::BlockFrame;
use std::io::{self, Cursor, Read, Write};
use std::time::Duration;

const MAX_RECOVERY_FRAME: usize = 2 * COMPRESSED_STREAM_BLOCK_SIZE + 32;
const RECOVERY_MAGIC: &[u8; 8] = b"ZARREC01";

/// Limits reconnection attempts during a single recoverable transfer.
#[derive(Debug, Clone, Copy)]
pub struct StreamRecoveryOptions {
    /// Maximum total reconnect attempts after the initial connection.
    pub max_reconnects: usize,
    /// Delay before each reconnect attempt.
    pub reconnect_delay: Duration,
}

impl Default for StreamRecoveryOptions {
    fn default() -> Self {
        Self {
            max_reconnects: 3,
            reconnect_delay: Duration::from_millis(100),
        }
    }
}

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::NotConnected
            | io::ErrorKind::TimedOut
            | io::ErrorKind::WouldBlock
    )
}

fn retry(error: io::Error, options: StreamRecoveryOptions, attempts: &mut usize) -> io::Result<()> {
    if !retryable(&error) || *attempts >= options.max_reconnects {
        return Err(error);
    }
    *attempts += 1;
    std::thread::sleep(options.reconnect_delay);
    Ok(())
}

fn connection<S: Read + Write>(
    current: &mut Option<S>,
    connect: &mut impl FnMut() -> io::Result<S>,
    options: StreamRecoveryOptions,
    attempts: &mut usize,
    sending: bool,
) -> io::Result<()> {
    while current.is_none() {
        let result = connect().and_then(|mut stream| {
            if sending {
                stream.write_all(RECOVERY_MAGIC)?;
                stream.flush()?;
            } else {
                let mut magic = [0; 8];
                stream.read_exact(&mut magic)?;
                if &magic != RECOVERY_MAGIC {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid recovery protocol",
                    ));
                }
            }
            Ok(stream)
        });
        match result {
            Ok(stream) => *current = Some(stream),
            Err(error) => retry(error, options, attempts)?,
        }
    }
    Ok(())
}

/// Sends a byte stream with compressed blocks and automatic retransmission.
///
/// Both endpoints must use this recovery protocol; it is not compatible with
/// `CompressedStream`. The connector must establish and authenticate the same
/// peer on every call and configure appropriate I/O timeouts. One encoded block
/// is retained until acknowledged. The source must not change during transfer.
/// Source errors, invalid acknowledgements, and non-transient connection errors
/// are returned without retry. A failure can leave partial output at the peer.
pub fn send_recoverable_stream<R: Read, S: Read + Write>(
    source: &mut R,
    options: StreamRecoveryOptions,
    mut connect: impl FnMut() -> io::Result<S>,
) -> io::Result<()> {
    let mut stream_id = [0; 16];
    getrandom::fill(&mut stream_id).map_err(|error| io::Error::other(error.to_string()))?;
    let mut current = None;
    let mut attempts = 0;
    let mut index = 0_u64;
    let mut buffer = vec![0; COMPRESSED_STREAM_BLOCK_SIZE];
    loop {
        let mut count = 0;
        while count < buffer.len() {
            match source.read(&mut buffer[count..]) {
                Ok(0) => break,
                Ok(read) => count += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        let (packet, expected) = if count == 0 {
            let mut packet = vec![0; 4];
            packet.extend_from_slice(&stream_id);
            packet.extend_from_slice(&index.to_le_bytes());
            let mut expected = vec![2];
            expected.extend_from_slice(&stream_id);
            expected.extend_from_slice(&index.to_le_bytes());
            (packet, expected)
        } else {
            let block_index = u32::try_from(index)
                .map_err(|_| io::Error::other("transport block index exhausted"))?;
            let encoded = encode_block(
                StreamBlockId {
                    stream_id,
                    block_index,
                },
                &buffer[..count],
            )?;
            let mut packet = Vec::with_capacity(4 + encoded.len());
            packet.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
            packet.extend_from_slice(&encoded);
            let mut expected = vec![1];
            expected.extend_from_slice(&stream_id);
            expected.extend_from_slice(&block_index.to_le_bytes());
            (packet, expected)
        };
        loop {
            connection(&mut current, &mut connect, options, &mut attempts, true)?;
            let stream = current.as_mut().expect("connection is established");
            let result = (|| {
                stream.write_all(&packet)?;
                stream.flush()?;
                let mut acknowledgement = vec![0; expected.len()];
                stream.read_exact(&mut acknowledgement)?;
                if acknowledgement != expected {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid recovery acknowledgement",
                    ));
                }
                Ok(())
            })();
            match result {
                Ok(()) => break,
                Err(error) => {
                    current = None;
                    retry(error, options, &mut attempts)?;
                }
            }
        }
        if count == 0 {
            return Ok(());
        }
        index += 1;
    }
}

enum Packet {
    Block(Vec<u8>),
    End([u8; 16], u64),
}

fn read_packet(stream: &mut impl Read) -> io::Result<Packet> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 {
        let mut id = [0; 16];
        let mut count = [0; 8];
        stream.read_exact(&mut id)?;
        stream.read_exact(&mut count)?;
        return Ok(Packet::End(id, u64::from_le_bytes(count)));
    }
    if length > MAX_RECOVERY_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery frame too large",
        ));
    }
    let mut encoded = vec![0; length];
    stream.read_exact(&mut encoded)?;
    Ok(Packet::Block(encoded))
}

/// Receives a recoverable byte stream and writes each block exactly once.
///
/// The connector must accept or establish the same authenticated peer on every
/// call. State is retained only while this function is running; process restarts
/// and transferring a session between receivers are not supported. Data is
/// acknowledged after `write_all`, not after durable storage. On error the
/// destination may contain partial output; stage it for atomic publication.
/// Completion is uncertain if the final acknowledgement is lost after it was
/// sent, so a sender error does not prove that the receiver failed.
pub fn receive_recoverable_stream<W: Write, S: Read + Write>(
    destination: &mut W,
    options: StreamRecoveryOptions,
    mut connect: impl FnMut() -> io::Result<S>,
) -> io::Result<()> {
    let mut current = None;
    let mut attempts = 0;
    let mut stream_id = None;
    let mut index = 0_u64;
    let mut previous: Option<Vec<u8>> = None;
    loop {
        connection(&mut current, &mut connect, options, &mut attempts, false)?;
        let stream = current.as_mut().expect("connection is established");
        let packet = match read_packet(stream) {
            Ok(packet) => packet,
            Err(error) => {
                current = None;
                retry(error, options, &mut attempts)?;
                continue;
            }
        };
        let (acknowledgement, finished) = match packet {
            Packet::Block(encoded) => {
                let (id, bytes) = decode_block(&encoded)?;
                if stream_id.is_some_and(|expected| expected != id.stream_id) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "recovery stream ID changed",
                    ));
                }
                if u64::from(id.block_index) == index {
                    destination.write_all(&bytes)?;
                    stream_id = Some(id.stream_id);
                    index += 1;
                    previous = Some(encoded);
                } else if index.checked_sub(1) != Some(u64::from(id.block_index))
                    || previous.as_ref() != Some(&encoded)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected recovery block",
                    ));
                }
                let mut ack = vec![1];
                ack.extend_from_slice(&id.stream_id);
                ack.extend_from_slice(&id.block_index.to_le_bytes());
                (ack, false)
            }
            Packet::End(id, count) => {
                if stream_id.is_some_and(|expected| expected != id) || count != index {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid recovery completion",
                    ));
                }
                stream_id = Some(id);
                let mut ack = vec![2];
                ack.extend_from_slice(&id);
                ack.extend_from_slice(&count.to_le_bytes());
                (ack, true)
            }
        };
        let result = stream
            .write_all(&acknowledgement)
            .and_then(|()| stream.flush());
        match result {
            Ok(()) if finished => return Ok(()),
            Ok(()) => {}
            Err(error) => {
                current = None;
                retry(error, options, &mut attempts)?;
            }
        }
    }
}

fn encode_block(id: StreamBlockId, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut contents = Vec::with_capacity(16 + bytes.len());
    contents.extend_from_slice(&id.stream_id);
    contents.extend_from_slice(bytes);
    let frame = BlockFrame::from_uncompressed_compressed(
        id.block_index,
        &contents,
        EncodingOptions::default().compression_level,
    )
    .map_err(io::Error::other)?;
    let mut encoded = Vec::new();
    frame.write_to(&mut encoded).map_err(io::Error::other)?;
    Ok(encoded)
}

fn decode_block(encoded: &[u8]) -> io::Result<(StreamBlockId, Vec<u8>)> {
    if encoded.len() > MAX_RECOVERY_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery frame too large",
        ));
    }
    let mut reader = Cursor::new(encoded);
    let frame = BlockFrame::read_from(&mut reader, MAX_RECOVERY_FRAME)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if frame.flags != 0 || reader.position() != encoded.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid recovery frame",
        ));
    }
    let contents = frame
        .uncompressed_at_most(COMPRESSED_STREAM_BLOCK_SIZE + 16)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if contents.len() <= 16 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty recovery block",
        ));
    }
    let mut stream_id = [0; 16];
    stream_id.copy_from_slice(&contents[..16]);
    Ok((
        StreamBlockId {
            stream_id,
            block_index: frame.block_index,
        },
        contents[16..].to_vec(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScriptedStream {
        input: Cursor<Vec<u8>>,
    }

    impl Read for ScriptedStream {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for ScriptedStream {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FailingDestination;

    impl Write for FailingDestination {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "destination failed",
            ))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FailingSource;

    impl Read for FailingSource {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "source failed"))
        }
    }

    fn wire_block(id: StreamBlockId, data: &[u8]) -> Vec<u8> {
        let encoded = encode_block(id, data).unwrap();
        let mut wire = (encoded.len() as u32).to_le_bytes().to_vec();
        wire.extend(encoded);
        wire
    }

    #[test]
    fn recovery_block_roundtrip_and_corruption() {
        let id = StreamBlockId {
            stream_id: [7; 16],
            block_index: 42,
        };
        let mut encoded = encode_block(id, b"small files together").unwrap();
        assert_eq!(
            decode_block(&encoded).unwrap(),
            (id, b"small files together".to_vec())
        );
        *encoded.last_mut().unwrap() ^= 1;
        assert_eq!(
            decode_block(&encoded).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn recovery_rejects_changed_replay() {
        let id = StreamBlockId {
            stream_id: [4; 16],
            block_index: 0,
        };
        let mut wire = RECOVERY_MAGIC.to_vec();
        wire.extend(wire_block(id, b"original"));
        wire.extend(wire_block(id, b"changed"));
        let mut stream = Some(ScriptedStream {
            input: Cursor::new(wire),
        });
        let mut output = Vec::new();
        let error =
            receive_recoverable_stream(&mut output, StreamRecoveryOptions::default(), || {
                Ok(stream.take().unwrap())
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(output, b"original");
    }

    #[test]
    fn recovery_does_not_retry_destination_failure() {
        let id = StreamBlockId {
            stream_id: [5; 16],
            block_index: 0,
        };
        let mut wire = RECOVERY_MAGIC.to_vec();
        wire.extend(wire_block(id, b"data"));
        let mut stream = Some(ScriptedStream {
            input: Cursor::new(wire),
        });
        let mut connections = 0;
        let error = receive_recoverable_stream(
            &mut FailingDestination,
            StreamRecoveryOptions::default(),
            || {
                connections += 1;
                Ok(stream.take().unwrap())
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert_eq!(connections, 1);
    }

    #[test]
    fn recovery_does_not_retry_invalid_acknowledgement() {
        let mut connections = 0;
        let error = send_recoverable_stream(
            &mut Cursor::new(b"data"),
            StreamRecoveryOptions::default(),
            || {
                connections += 1;
                Ok(ScriptedStream {
                    input: Cursor::new(vec![0; 21]),
                })
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(connections, 1);
    }

    #[test]
    fn recovery_does_not_retry_source_failure() {
        let mut connections = 0;
        let error = send_recoverable_stream::<_, ScriptedStream>(
            &mut FailingSource,
            StreamRecoveryOptions::default(),
            || {
                connections += 1;
                Err(io::Error::other("unexpected connection"))
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(connections, 0);
    }

    #[test]
    fn recovery_accepts_empty_stream() {
        let mut wire = RECOVERY_MAGIC.to_vec();
        wire.extend_from_slice(&0_u32.to_le_bytes());
        wire.extend_from_slice(&[3; 16]);
        wire.extend_from_slice(&0_u64.to_le_bytes());
        let mut stream = Some(ScriptedStream {
            input: Cursor::new(wire),
        });
        let mut output = Vec::new();
        receive_recoverable_stream(&mut output, StreamRecoveryOptions::default(), || {
            Ok(stream.take().unwrap())
        })
        .unwrap();
        assert!(output.is_empty());
    }
}

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use zeroize::Zeroizing;

pub const VERSION: u32 = 1;
pub const MAX_MESSAGE: usize = 1024 * 1024;
pub const MAX_PASSWORD_BYTES: usize = 4096;
pub const MAX_PASSWORD_COMMITS: usize = 64;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub id: u64,
    pub operation: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub id: u64,
    pub result: Option<serde_json::Value>,
    pub error: Option<ProtocolError>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolError {
    pub code: String,
    pub message: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordManifest {
    pub default: bool,
    pub commits: Vec<String>,
}

pub fn read_message<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid message length",
        ));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write_message(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "message too large",
        ));
    }
    writer.write_all(&(bytes.len() as u32).to_be_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

#[allow(
    dead_code,
    reason = "shared protocol is compiled separately by client and server"
)]
pub fn read_secret(reader: &mut impl Read) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_PASSWORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid password length",
        ));
    }
    let mut bytes = Zeroizing::new(vec![0; length]);
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[allow(
    dead_code,
    reason = "shared protocol is compiled separately by client and server"
)]
pub fn write_secret(writer: &mut impl Write, secret: &[u8]) -> io::Result<()> {
    if secret.is_empty() || secret.len() > MAX_PASSWORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid password length",
        ));
    }
    writer.write_all(&(secret.len() as u32).to_be_bytes())?;
    writer.write_all(secret)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_frames_preserve_bytes_and_enforce_bounds() {
        let mut frame = Zeroizing::new(Vec::new());
        write_secret(&mut *frame, b"secret\0\xff\n").unwrap();
        assert_eq!(
            &*read_secret(&mut frame.as_slice()).unwrap(),
            b"secret\0\xff\n"
        );
        for length in [0_u32, (MAX_PASSWORD_BYTES + 1) as u32] {
            assert_eq!(
                read_secret(&mut length.to_be_bytes().as_slice())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        assert_eq!(
            read_secret(&mut [0, 0, 0, 2, b'x'].as_slice())
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(write_secret(&mut Vec::new(), &[]).is_err());
    }

    #[test]
    fn frames_round_trip_and_reject_invalid_lengths() {
        let request = Request {
            version: VERSION,
            id: 42,
            operation: "info".into(),
            parameters: serde_json::Value::Null,
        };
        let mut bytes = Vec::new();
        write_message(&mut bytes, &request).unwrap();
        let decoded: Request = read_message(&mut bytes.as_slice()).unwrap();
        assert_eq!(decoded.id, 42);
        assert_eq!(decoded.operation, "info");
        for length in [0_u32, (MAX_MESSAGE + 1) as u32] {
            assert_eq!(
                read_message::<Request>(&mut length.to_be_bytes().as_slice())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn rejects_unknown_fields_and_truncated_messages() {
        let data = br#"{"version":1,"id":1,"operation":"info","extra":true}"#;
        let mut frame = (data.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(data);
        assert_eq!(
            read_message::<Request>(&mut frame.as_slice())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_message::<Request>(&mut [0, 0, 0, 2, b'{'].as_slice())
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}

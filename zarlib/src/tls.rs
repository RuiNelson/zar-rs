//! Optional TLS transport for synchronous TCP connections.
//!
//! The client authenticates the server using certificates from an explicit PEM
//! trust store and a DNS name or IP address. The server does not authenticate
//! clients; applications must provide their own client authentication if needed.
//! This transport is independent of ZAR archive encryption and is unavailable
//! on WASI targets.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::{ClientConnection, RootCertStore, ServerConnection, StreamOwned};

/// A reusable TLS server configuration, including its certificate and private key.
#[derive(Clone)]
pub struct ServerConfig(Arc<rustls::ServerConfig>);

impl fmt::Debug for ServerConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServerConfig")
            .finish_non_exhaustive()
    }
}

/// A reusable TLS client configuration with an explicit trust store.
#[derive(Clone)]
pub struct ClientConfig(Arc<rustls::ClientConfig>);

impl fmt::Debug for ClientConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClientConfig")
            .finish_non_exhaustive()
    }
}

enum Transport {
    Plain(TcpStream),
    Client(StreamOwned<ClientConnection, TcpStream>),
    Server(StreamOwned<ServerConnection, TcpStream>),
}

/// A synchronous plaintext or TLS TCP connection.
pub struct Connection(Transport);

impl fmt::Debug for Connection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let transport = match &self.0 {
            Transport::Plain(_) => "plain",
            Transport::Client(_) => "tls client",
            Transport::Server(_) => "tls server",
        };
        formatter
            .debug_struct("Connection")
            .field("transport", &transport)
            .finish()
    }
}

impl Connection {
    pub(crate) fn is_tls_client(&self) -> bool {
        matches!(&self.0, Transport::Client(_))
    }

    pub(crate) fn is_tls_server(&self) -> bool {
        matches!(&self.0, Transport::Server(_))
    }

    /// Wraps a TCP socket without TLS.
    pub fn plain(socket: TcpStream) -> Self {
        Self(Transport::Plain(socket))
    }

    /// Returns the underlying socket only when this connection is plaintext.
    pub fn plain_socket(&self) -> Option<&TcpStream> {
        match &self.0 {
            Transport::Plain(socket) => Some(socket),
            _ => None,
        }
    }

    /// Sets the read timeout on the underlying TCP socket.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match &self.0 {
            Transport::Plain(socket) => socket.set_read_timeout(timeout),
            Transport::Client(stream) => stream.sock.set_read_timeout(timeout),
            Transport::Server(stream) => stream.sock.set_read_timeout(timeout),
        }
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            Transport::Plain(stream) => stream.read(buffer),
            Transport::Client(stream) => stream.read(buffer),
            Transport::Server(stream) => stream.read(buffer),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match &mut self.0 {
            Transport::Plain(stream) => stream.write(buffer),
            Transport::Client(stream) => stream.write(buffer),
            Transport::Server(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.0 {
            Transport::Plain(stream) => stream.flush(),
            Transport::Client(stream) => stream.flush(),
            Transport::Server(stream) => stream.flush(),
        }
    }
}

/// Loads a PEM certificate chain and private key for a server without client authentication.
///
/// Returns an error if either file cannot be read or contains invalid TLS credentials.
pub fn server_config(cert: &Path, key: &Path) -> Result<ServerConfig, Box<dyn Error>> {
    let certificates = rustls_pemfile::certs(&mut BufReader::new(File::open(cert)?))
        .collect::<Result<Vec<_>, _>>()?;
    let key = rustls_pemfile::private_key(&mut BufReader::new(File::open(key)?))?
        .ok_or("TLS private key not found")?;
    Ok(ServerConfig(Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certificates, key)?,
    )))
}

/// Loads the PEM certificates trusted by a client; system roots are not added.
///
/// Returns an error if the file cannot be read, contains invalid certificates,
/// or contains no certificates.
pub fn client_config(ca: &Path) -> Result<ClientConfig, Box<dyn Error>> {
    let mut roots = RootCertStore::empty();
    for certificate in rustls_pemfile::certs(&mut BufReader::new(File::open(ca)?)) {
        roots.add(certificate?)?;
    }
    if roots.is_empty() {
        return Err("TLS CA file contains no certificates".into());
    }
    Ok(ClientConfig(Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth(),
    )))
}

/// Wraps a server socket; the TLS handshake occurs on the first read or write.
///
/// Returns an error if the TLS connection cannot be initialized.
pub fn server(socket: TcpStream, config: ServerConfig) -> Result<Connection, Box<dyn Error>> {
    Ok(Connection(Transport::Server(StreamOwned::new(
        ServerConnection::new(config.0)?,
        socket,
    ))))
}

/// Performs a TLS client handshake and verifies the server's DNS name or IP address.
///
/// Returns an error on an invalid name, handshake failure, or certificate verification
/// failure. Set socket timeouts before calling this function when required.
pub fn client(
    mut socket: TcpStream,
    config: ClientConfig,
    name: &str,
) -> Result<Connection, Box<dyn Error>> {
    let mut connection = ClientConnection::new(config.0, name.to_owned().try_into()?)?;
    while connection.is_handshaking() {
        connection.complete_io(&mut socket)?;
    }
    Ok(Connection(Transport::Client(StreamOwned::new(
        connection, socket,
    ))))
}

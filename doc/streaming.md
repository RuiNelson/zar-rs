# Streaming support

This guide describes `zarlib` streaming, the TCP examples, and a supplied
Linux bandwidth-test run. For API details and more examples, see the
[developer guide](./zarlib-developer-guide.md#streaming-regular-files).

## Library APIs

`create_archive_from_readers` consumes named regular-file `Read` inputs in
blocks and writes a single-commit ZAR to an empty, seekable `Write + Seek`
destination. It supports optional encryption but does not deduplicate inputs
or collect filesystem metadata. `extract_single_file_to_writer` reads a
seekable archive and writes one selected regular file to a `Write` destination.
It validates selected data and the file checksum; it does not necessarily
validate unselected blocks. Use `check_archive_with_recovery` to check the
whole archive.

`CompressedStream` wraps readable and writable transports in checksummed,
compressed ZAR blocks in both directions. It combines consecutive writes up
to 1 MiB and splits larger transfers across blocks. Call `flush` before
waiting for a peer; `finish` flushes and returns the underlying stream. Block
checksums detect corruption but do not authenticate or encrypt the transport.
Each block ID combines a random 128-bit ID for its transfer direction with a
32-bit block index; indexes never wrap. The ID is carried in the compressed,
checksummed block. `last_read_block` reports only fully delivered blocks, and
`next_write_block` identifies a block even after a partial write failure.
`CompressedStream::resume` restores the next read and write IDs at block
boundaries. Callers must coordinate acknowledgements, preserve the original
block data and boundaries, and roll back partial delivery before replaying.
IDs are collision-resistant, not mathematically guaranteed unique. Automatic
reconnection and retransmission are not implemented by the examples.

For opt-in automatic recovery, use `send_recoverable_stream` and
`receive_recoverable_stream` on opposite ends of a connection. They use a
separate `ZARREC01` protocol, not the `CompressedStream` or example protocols.
Pass each function a connector closure that creates or accepts a fresh
`Read + Write` connection on every call, including after a disconnect. The
closure must select and authenticate the same peer each time, reestablish TLS
when used, and configure read and write timeouts. `StreamRecoveryOptions`
limits total reconnects and specifies the delay; its default is three
reconnects with a 100 ms delay. A zero limit disables retries.

The sender reads up to 1 MiB at a time, retaining the exact compressed block
until the receiver acknowledges it. The receiver writes a validated block once
and recognizes a repeated block when its acknowledgement was lost. Connection
failures are retried; corrupt frames, protocol errors, source errors and
destination errors are not. Retry state is in memory only. Keep the source
unchanged throughout the transfer and stage output if atomic publication is
needed. An acknowledgement means the destination accepted a write, not that it
is durable. A lost final acknowledgement can leave the sender uncertain whether
the receiver completed. Each invocation transfers one direction; use separate
connections for simultaneous bidirectional transfers. These APIs do not add
recovery to the example clients or servers.

The archive must be seekable because its headers follow its data. These APIs
buffer blocks and metadata rather than requiring a whole file in memory. An
error may leave partial output, so callers should stage output when atomic
publication is needed.

On non-WASI targets, `zarlib::tls` also provides synchronous TCP transport.
Create a server configuration with `server_config` using a PEM certificate
chain and private key, or a client configuration with `client_config` using a
PEM trust store. Wrap an existing `TcpStream` with `server` or `client`; the
client additionally verifies the server's DNS name or IP address. Set socket
timeouts before wrapping. The client handshake completes during `client`,
whereas the server handshake occurs on the first read or write. TLS is
independent of archive encryption. `zarlib::auth` provides a username/password
handshake over TLS, Argon2id user records, and a shared per-user login attempt
limiter. Applications manage user records and authorization themselves.

## TCP examples

The [streaming server](../zarlib/examples/streaming_server.rs) has two modes:

1. **File:** send one regular file in compressed blocks to one connection. The
   [tree client](../zarlib/examples/streaming_tree_client.rs) can save a
   received ZAR or stage it and extract its tree.
2. **Directory:** serve requests for archives directly inside a directory.
   The [selection client](../zarlib/examples/streaming_client.rs) lists
   archives or requests regular files from one named ZAR. Patterns and archive
   names are case-sensitive; repeated `--select` patterns are supported, and
   omitting them selects all regular files. Matching paths are preserved.

For directory mode, start the server and run the client in another terminal:

```sh
cargo run --release -p zarlib --example streaming_server -- 127.0.0.1:7878 testdata
cargo run --release -p zarlib --example streaming_client -- 127.0.0.1:7878 --list
cargo run --release -p zarlib --example streaming_client -- 127.0.0.1:7878 \
  --zar linux-4.0.1.zar --output output --select '*.txt'
```

The client defaults to the current output directory and refuses existing files
unless `--force` is used. It displays progress on an interactive terminal;
`--no-progress` disables it. The server logs requests unless `--quiet` is used.
The directory protocol sends selected files in compressed blocks, preparing one
file at a time; files larger than 8 MiB are staged temporarily. Case-distinct
paths remain distinct on the server, but can collide on a case-insensitive
client filesystem. With `--force`, such a collision can overwrite an earlier
received file. Failed transfers may leave partial output.

The examples use plaintext by default. For optional TLS, configure the server
with `--tls-cert server.pem --tls-key server-key.pem` and either client with
`--tls-ca ca.pem --tls-server-name localhost`, substituting the trusted CA and
the name or IP in the server certificate. The server certificate file contains
the PEM certificate chain; the key file contains its PEM private key. Both
options on each side are required together. TLS authenticates the server and
encrypts the connection. Client authentication is optional and described below.

For example, with a certificate for `localhost`:

```sh
cargo run --release -p zarlib --example streaming_server -- \
  127.0.0.1:7878 testdata --tls-cert server.pem --tls-key server-key.pem
cargo run --release -p zarlib --example streaming_client -- \
  127.0.0.1:7878 --list --tls-ca ca.pem --tls-server-name localhost
```

For file mode, start the server with a ZAR file instead of the directory, then
use `streaming_tree_client 127.0.0.1:7878 archive received.zar --tls-ca ca.pem
--tls-server-name localhost` to receive it.
The legacy client also accepts these TLS options when receiving a single file
into a new archive.

### Client authentication

For username/password authentication, create a password file with 1 to 256
bytes. Its bytes are the password exactly, including any newline; restrict file
permissions to the account running the client. Generate a salted Argon2id user
record and store it in a server-side user database:

```sh
cargo run --release -p zarlib --example streaming_user -- alice password-file > users.txt
```

The database contains one `username:hash` record per line. Usernames are
case-sensitive, 1 to 64 ASCII bytes, and may contain letters, digits, `.`, `_`
and `-`. Repeat the generator for additional users and protect the database
from unauthorized changes. Start the server with `--users users.txt` in
addition to `--tls-cert` and `--tls-key`. All clients must then provide
`--username alice --password-file password-file` alongside `--tls-ca` and
`--tls-server-name`. Authentication occurs before listing or transferring data
and does not fall back to plaintext. Without `--users`, the server accepts
unauthenticated connections; clients configured for authentication require an
authenticated server.

The examples allow five attempts per user per 60-second fixed window, including
successful attempts; unknown names share one bucket. The limit is in-memory,
resets on restart, and can be exhausted by someone who knows a username.
These are sequential demonstrations with no per-user permissions or account
management. Do not expose them to untrusted clients or networks.
The password file and user database must be provisioned securely; the generator
does not create or protect them automatically.

Directory mode requires `ZARREQ05` server support; the server also accepts
older uncompressed `ZARREQ01`, `ZARREQ02`, and `ZARREQ03` requests and
compressed `ZARREQ04` requests without stream IDs. Current file-mode clients
accept older uncompressed and `ZARFIL04` servers, but older clients cannot
read the new `ZARFIL05` response. See the
[protocol and limitations](./zarlib-developer-guide.md#tcp-streaming-example).

## Language-binding TCP examples

These examples demonstrate extracting one regular file from a fixed,
seekable ZAR archive and sending its uncompressed bytes over TCP. A client
requests an exact, case-sensitive entry path. The Python, C, C++, Go, C#,
Java JNI, Java FFM, Lua, and Node.js/WASI examples can interoperate with
each other. They use a **different protocol** from the Rust TCP examples
above; do not mix the two. They do not support passwords, archive listing,
patterns, progress bars, or selecting the archive remotely.

The request is a big-endian 32-bit byte length followed by a UTF-8 entry
path. Responses consist of big-endian 32-bit lengths and data chunks, with
a zero length marking successful completion. Paths and chunks are limited
to 65,536 bytes. A disconnect without the completion marker is a failure;
the server logs the underlying error. Except for the Lua stdout client,
clients create a new output file exclusively and remove partial output on
failure. The Node server stages the extracted entry in a temporary file
because WASI stream callbacks are synchronous and Node sockets are
asynchronous. The other servers stream directly to the socket.

These examples have no authentication, encryption, or request timeout.
Run them only on trusted networks and use trusted archives. The server
exposes every regular file in its configured archive; bind to loopback
unless wider access is explicitly intended. The archive must not change
during extraction.

All commands below are run from the repository root. Start a server in one
terminal and run a client in another; any binding client can talk to any
binding server. Substitute an existing archive and entry path as needed.
Follow each binding's README for its build and runtime prerequisites.

### Python

After building/installing `pyzarlib` as described in its
[README](../bindings/pyzarlib/README.md):

```sh
python bindings/pyzarlib/examples/tcp_streaming.py server 127.0.0.1 7878 testdata/small_archive.zar
python bindings/pyzarlib/examples/tcp_streaming.py client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

### C and C++

These network examples use POSIX sockets and the Linux `MSG_NOSIGNAL` flag.
Build and run them on Linux:

```sh
cargo build -p czarlib -p cxxzarlib
cc -std=c11 -I bindings/czarlib/include bindings/czarlib/examples/tcp_streaming.c \
  -L target/debug -lczarlib -Wl,-rpath,"$PWD/target/debug" -o target/zar-tcp-c
c++ -std=c++17 -I bindings/cxxzarlib/include bindings/cxxzarlib/examples/tcp_streaming.cpp \
  target/debug/libcxxzarlib.a -ldl -lpthread -lm -o target/zar-tcp-cxx
target/zar-tcp-c server 127.0.0.1 7878 testdata/small_archive.zar
target/zar-tcp-cxx client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

Either executable can run as `server` or `client`.

### Go

Build `czarlib` first, then from the Go module directory:

```sh
cargo build -p czarlib
cd bindings/gozarlib
go run ./examples/tcp_streaming server 127.0.0.1:7878 ../../testdata/small_archive.zar
go run ./examples/tcp_streaming client 127.0.0.1:7878 small_archive/MAINTAINERS output.txt
```

### C\#

Build `czarlib` and ensure it is on the native library search path. On Linux:

```sh
cargo build -p czarlib
export LD_LIBRARY_PATH="$PWD/target/debug${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
dotnet run --project bindings/csharpzarlib/examples/TcpStreaming -- server 127.0.0.1 7878 testdata/small_archive.zar
dotnet run --project bindings/csharpzarlib/examples/TcpStreaming -- client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

### Java

Both bindings use the shared [TCP framing helper](../examples/tcp-streaming/TcpStreaming.java).
The following Linux commands use JDK 25+, Maven, and the respective native
libraries. Run the server and client commands in separate terminals.

```sh
./bindings/jzarlib-jni/build-native.sh
mvn -f bindings/jzarlib-jni/pom.xml compile
mkdir -p bindings/jzarlib-jni/target/tcp-example
javac -cp bindings/jzarlib-jni/target/classes -d bindings/jzarlib-jni/target/tcp-example \
  examples/tcp-streaming/TcpStreaming.java bindings/jzarlib-jni/examples/TcpStreamingJni.java
java -Dzar.jni.library="$PWD/bindings/jzarlib-jni/target/native/libzarlib_jni.so" \
  -cp bindings/jzarlib-jni/target/classes:bindings/jzarlib-jni/target/tcp-example TcpStreamingJni \
  server 127.0.0.1 7878 testdata/small_archive.zar
java -cp bindings/jzarlib-jni/target/classes:bindings/jzarlib-jni/target/tcp-example TcpStreamingJni \
  client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

For FFM:

```sh
cargo build --release -p czarlib
mvn -f bindings/jzarlib-ffm/pom.xml compile
mkdir -p bindings/jzarlib-ffm/target/tcp-example
javac -cp bindings/jzarlib-ffm/target/classes -d bindings/jzarlib-ffm/target/tcp-example \
  examples/tcp-streaming/TcpStreaming.java bindings/jzarlib-ffm/examples/TcpStreamingFfm.java
java --enable-native-access=ALL-UNNAMED -Dzar.library="$PWD/target/release/libczarlib.so" \
  -cp bindings/jzarlib-ffm/target/classes:bindings/jzarlib-ffm/target/tcp-example TcpStreamingFfm \
  server 127.0.0.1 7878 testdata/small_archive.zar
java -cp bindings/jzarlib-ffm/target/classes:bindings/jzarlib-ffm/target/tcp-example TcpStreamingFfm \
  client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

### Lua

In addition to the [Lua binding prerequisites](../bindings/luazarlib/README.md),
install LuaSocket for Lua 5.4. Set `LUA_PATH`, `LUA_CPATH`, and
`LD_LIBRARY_PATH` as shown in that README, then run:

```sh
lua5.4 bindings/luazarlib/examples/tcp_streaming.lua server 127.0.0.1 7878 testdata/small_archive.zar
lua5.4 bindings/luazarlib/examples/tcp_streaming.lua client 127.0.0.1 7878 small_archive/MAINTAINERS > output.txt
```

The Lua client writes to stdout. Shell redirection can overwrite a file and
leaves partial output on failure; check the command's exit status.

### Node.js/WASI

Build the [Node adapter](../bindings/wasizarlib/nodejs/README.md) first:

```sh
node bindings/wasizarlib/nodejs/examples/tcp-streaming.mjs server 127.0.0.1 7878 testdata/small_archive.zar
node bindings/wasizarlib/nodejs/examples/tcp-streaming.mjs client 127.0.0.1 7878 small_archive/MAINTAINERS output.txt
```

Networking is supplied by the Node host, not by the WASI component.

## Bandwidth test

On Linux, run the [test script](../scripts/test_streaming_bandwidth.py) from the
repository root:

```sh
python scripts/test_streaming_bandwidth.py
```

The script requires `cargo`, `unshare`, `ip`, and `tc`, permission to create
unprivileged user and network namespaces, and sufficient temporary disk space.
It builds release examples, extracts a reference tree, and runs two transfers
over an isolated, rate-limited loopback. `--archive PATH` selects another
existing archive; `--timeout SECONDS` sets the timeout per transfer.

The two cases use **file mode**, not directory selection mode:

- **ZAR to archive:** the server sends the ZAR; the client writes a ZAR file.
  The test compares its size and SHA-256 hash with the source.
- **ZAR to tree:** the server sends the ZAR; the client stages the complete
  archive and then extracts it. The test compares paths, regular-file content
  hashes, directories, and symlink targets with the reference extraction.
  Both extractions use the existing `rename` collision policy.

The timed interval includes client output and, in tree mode, extraction; it
excludes reference extraction, building, and final verification. The script
samples each process's CPU and resident set size (RSS) approximately every
0.5 seconds. CPU is expressed as 100% per core, so values above 100% indicate
multiple cores. RSS peaks are sampled estimates; the combined peak is the
maximum sum observed at one sample, not the sum of individual peak values.

Throughput uses decimal Mbit/s and the complete timed interval:

```text
effective throughput = bytes * 8 / elapsed_seconds / 1,000,000
```

The archive figure uses the source ZAR size; the uncompressed figure uses the
size of the original regular-file contents. Neither measures bytes on the wire,
which include transport framing and may be reduced by transport compression.
The reported elapsed time is rounded, so recalculating from it may differ
slightly from the printed throughput.

## Supplied Linux 4.0.1 run

This is one user-supplied run of the earlier uncompressed file transport, not a
statistical benchmark for the current transport. The reference
extraction of `testdata/linux-4.0.1.zar` reported **2.89 s**. Both cases
transferred **120,475,375 compressed bytes**, representing **550,572,641
uncompressed regular-file bytes** (approximately 4.57 times as many bytes).
The log labels the network as isolated loopback with a **100 Mbit/s TBF**.
Both outputs were reported as verified.

### Summary

| Measurement | ZAR to archive | ZAR to tree |
| --- | ---: | ---: |
| Elapsed including client output | 9.65 s | 11.48 s |
| Effective compressed throughput | 99.867 Mbit/s | 83.989 Mbit/s |
| Effective uncompressed throughput | 456.394 Mbit/s | 383.830 Mbit/s |
| Server CPU average / sampled peak | 1.0% / 2.0% | 0.9% / 2.0% |
| Client CPU average / sampled peak | 3.1% / 6.0% | 47.8% / 445.4% |
| Server / client sampled RSS peak | 2.7 / 2.6 MiB | 2.8 / 261.4 MiB |
| Combined sampled RSS peak | 5.2 MiB | 261.4 MiB |
| Samples | 19 | 22 |
| Output | verified | verified |

Archive mode measures transferring and saving the compressed stream. Tree
mode includes extraction after receipt, so its longer elapsed time and lower
effective rate include decompression and filesystem work. Its later client
samples show a rise in CPU and RSS: the 445.4% sampled peak corresponds to
approximately 4.45 cores during that interval. Server RSS reaching zero is
consistent with the server having finished while the client continues. These
are observations from this run, not guarantees for other machines or data.

### Samples: ZAR to archive

| Time (s) | Server CPU % | Server RSS MiB | Client CPU % | Client RSS MiB |
| ---: | ---: | ---: | ---: | ---: |
| 0.5 | 2.0 | 2.7 | 2.0 | 2.6 |
| 1.0 | 0.0 | 2.7 | 4.0 | 2.6 |
| 1.5 | 2.0 | 2.7 | 2.0 | 2.6 |
| 2.0 | 0.0 | 2.7 | 4.0 | 2.6 |
| 2.5 | 2.0 | 2.7 | 2.0 | 2.6 |
| 3.0 | 0.0 | 2.7 | 6.0 | 2.6 |
| 3.5 | 2.0 | 2.7 | 2.0 | 2.6 |
| 4.0 | 0.0 | 2.7 | 4.0 | 2.6 |
| 4.5 | 2.0 | 2.7 | 2.0 | 2.6 |
| 5.0 | 2.0 | 2.7 | 4.0 | 2.6 |
| 5.5 | 0.0 | 2.7 | 2.0 | 2.6 |
| 6.0 | 0.0 | 2.7 | 2.0 | 2.6 |
| 6.5 | 2.0 | 2.7 | 6.0 | 2.6 |
| 7.0 | 0.0 | 2.7 | 2.0 | 2.6 |
| 7.5 | 2.0 | 2.7 | 4.0 | 2.6 |
| 8.0 | 0.0 | 2.7 | 2.0 | 2.6 |
| 8.5 | 2.0 | 2.7 | 4.0 | 2.6 |
| 9.0 | 0.0 | 2.7 | 2.0 | 2.6 |
| 9.5 | 2.0 | 0.0 | 2.0 | 2.6 |

### Samples: ZAR to tree

| Time (s) | Server CPU % | Server RSS MiB | Client CPU % | Client RSS MiB |
| ---: | ---: | ---: | ---: | ---: |
| 0.5 | 0.0 | 2.8 | 2.0 | 2.8 |
| 1.0 | 2.0 | 2.8 | 2.0 | 2.8 |
| 1.5 | 2.0 | 2.8 | 4.0 | 2.8 |
| 2.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 2.5 | 2.0 | 2.8 | 2.0 | 2.8 |
| 3.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 3.5 | 0.0 | 2.8 | 2.0 | 2.8 |
| 4.0 | 2.0 | 2.8 | 4.0 | 2.8 |
| 4.5 | 2.0 | 2.8 | 2.0 | 2.8 |
| 5.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 5.5 | 2.0 | 2.8 | 2.0 | 2.8 |
| 6.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 6.5 | 0.0 | 2.8 | 4.0 | 2.8 |
| 7.0 | 2.0 | 2.8 | 2.0 | 2.8 |
| 7.5 | 2.0 | 2.8 | 2.0 | 2.8 |
| 8.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 8.5 | 2.0 | 2.8 | 4.0 | 2.8 |
| 9.0 | 0.0 | 2.8 | 2.0 | 2.8 |
| 9.5 | 2.0 | 0.0 | 4.0 | 2.8 |
| 10.0 | 0.0 | 0.0 | 100.0 | 91.4 |
| 10.5 | 0.0 | 0.0 | 96.0 | 136.4 |
| 11.0 | 0.0 | 0.0 | 445.4 | 261.4 |

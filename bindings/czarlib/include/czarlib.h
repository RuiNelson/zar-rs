#ifndef CZARLIB_H
#define CZARLIB_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Run a ZAR archive operation using a UTF-8 JSON object as input.
 *
 * Supported operation names:
 *   create_archive, add_archive, remove_archive, read_custom_metadata,
 *   update_custom_metadata, update_commit_details, join_archive, undo_archive, remove_archive_commits,
 *   encrypt_archive_commits, decrypt_archive_commits, check_archive,
 *   info_archive, cross_commit_references, list_archive, diff_archive, grep_archive, extract_archive,
 *   extract_archive_to_memory
 *
 * Returns 0 on success and stores an allocated JSON response in response_json.
 * Returns 1 for an operation/request error and stores the message in
 * error_message. Returns 2 for invalid pointers or an output allocation error,
 * and 3 if a Rust panic is caught. The two output slots are initialized to
 * NULL. Release any returned string with czarlib_string_free().
 *
 * read_custom_metadata accepts {"archive":"..."} and returns an object whose
 * values are strings, signed integers, or finite numbers. update_custom_metadata
 * accepts {"archive":"...","set":{"key":"value"},"remove":["key"]} and
 * returns JSON null. See README.md for details and C examples.
 */
int czarlib_execute_json(
    const char *operation,
    const char *request_json,
    char **response_json,
    char **error_message
);

typedef struct {
    const unsigned char *data;
    size_t length;
} czarlib_bytes;

typedef struct {
    const char *commit;
    czarlib_bytes password;
} czarlib_commit_password;

/*
 * Remove selected commit IDs. archive, commit IDs, and optional output are
 * UTF-8 strings. NULL output replaces the source archive. A NULL default
 * password means absent; a non-NULL pointer with length zero is an empty
 * password. Each per-commit password must have non-NULL data even when empty.
 * The arrays may be NULL only if their respective counts are zero.
 * Password bytes can contain NUL and need not be UTF-8; they remain caller-owned.
 *
 * replay_validated and error_message are required writable, non-aliasing
 * slots. Both are initialized to zero/NULL. replay_validated is 1 only when
 * all retained headers were replayed. On error, return codes and error ownership
 * match czarlib_execute_json.
 */
int czarlib_remove_archive_commits(
    const char *archive, const char *const *commits, size_t commit_count,
    const char *output, const czarlib_bytes *default_password,
    const czarlib_commit_password *passwords, size_t password_count,
    int *replay_validated, char **error_message);

typedef int (*czarlib_read_callback)(void *context, unsigned char *buffer,
                                     size_t capacity, size_t *count);
typedef int (*czarlib_write_callback)(void *context, const unsigned char *buffer,
                                      size_t length, size_t *count);
typedef int (*czarlib_seek_callback)(void *context, int32_t origin,
                                     int64_t offset, uint64_t *position);

typedef struct {
    void *context;
    czarlib_read_callback read;
    czarlib_write_callback write;
    czarlib_seek_callback seek;
} czarlib_stream;

typedef struct {
    const char *path;
    czarlib_stream stream;
} czarlib_stream_input;

/*
 * Synchronous streaming operations. Pointers and callbacks are never retained.
 * The archive must initially be empty for creation and support write+seek; each
 * input requires read. Extraction requires archive read+seek and output write.
 * Paths and options_json are UTF-8; options_json must be a JSON object.
 * inputs may be NULL only if input_count is zero. written is initialized to zero.
 *
 * Callbacks return zero for success, nonzero for failure; read/write set count
 * to at most the supplied capacity/length. Short transfers are allowed; zero
 * read means EOF, while a zero write makes no progress and fails the operation.
 * Seek origins 0, 1, 2 mean start, current, end; position is the resulting
 * absolute offset, at most INT64_MAX. Callbacks must not unwind across the ABI.
 *
 * Returns 0 on success, 1 for request/operation/callback errors, 2 for invalid
 * pointers or callbacks or error allocation failure, and 3 for a caught Rust
 * panic. error_message is a required writable slot, initialized to NULL and
 * freed with czarlib_string_free. On failure destinations may contain partial
 * data; callers own and must flush/close their streams.
 */
int czarlib_create_archive_from_readers(const czarlib_stream *archive,
    const czarlib_stream_input *inputs, size_t input_count,
    const char *options_json, char **error_message);
int czarlib_extract_single_file_to_writer(const czarlib_stream *archive,
    const char *path, const czarlib_stream *output, const char *options_json,
    uint64_t *written, char **error_message);

typedef struct czarlib_compressed_stream czarlib_compressed_stream;
typedef int (*czarlib_flush_callback)(void *context);
typedef struct {
    uint8_t stream_id[16];
    uint32_t block_index;
} czarlib_stream_block_id;

/*
 * Stateful compressed transport. The stream callbacks and context are retained
 * until free; the caller owns them and must keep them valid. At least one of
 * read/write is required; write also requires flush. Callbacks must not unwind
 * or reenter the same handle. Calls on one handle must be externally serialized.
 * The seek callback is unused.
 *
 * Set legacy to 1 for the older format (no block IDs); otherwise set it to 0.
 * Optional next_write and next_read IDs resume identified streams at block
 * boundaries. They must be NULL for legacy streams. Resume does not reconnect,
 * acknowledge, or replay data; callers must coordinate and replay identical
 * blocks themselves.
 *
 * Read and write may transfer fewer bytes than requested; a zero read is EOF.
 * Flush emits buffered data and invokes the underlying flush callback. Free
 * does not flush, close, or free the caller's transport and discards buffered
 * data. Explicitly flush before free. Decoded but unread bytes are discarded.
 * Block IDs are returned via present=0 or present=1 plus id; last_read is set
 * only after the whole block is delivered. Checksums do not authenticate or
 * encrypt data. Returns/status/error ownership follow the streaming operations
 * above; all output slots must be non-NULL and non-aliasing.
 */
int czarlib_compressed_stream_new(const czarlib_stream *transport,
    czarlib_flush_callback flush, int legacy,
    const czarlib_stream_block_id *next_write, const czarlib_stream_block_id *next_read,
    czarlib_compressed_stream **result, char **error_message);
int czarlib_compressed_stream_read(czarlib_compressed_stream *stream,
    unsigned char *buffer, size_t capacity, size_t *count, char **error_message);
int czarlib_compressed_stream_write(czarlib_compressed_stream *stream,
    const unsigned char *buffer, size_t length, size_t *count, char **error_message);
int czarlib_compressed_stream_flush(czarlib_compressed_stream *stream, char **error_message);
/* which: 0=last written, 1=last read, 2=next write */
int czarlib_compressed_stream_block_id(const czarlib_compressed_stream *stream,
    int which, czarlib_stream_block_id *id, int *present, char **error_message);
/* NULL is accepted. */
void czarlib_compressed_stream_free(czarlib_compressed_stream *stream);

/* Free a returned error or JSON response. NULL is accepted. */
void czarlib_string_free(char *value);

#ifdef __cplusplus
}
#endif

#endif

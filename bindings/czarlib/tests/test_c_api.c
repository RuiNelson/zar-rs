#define _XOPEN_SOURCE 700

#include "czarlib.h"

#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define REQUIRE(condition)                                                      \
    do {                                                                        \
        if (!(condition)) {                                                     \
            fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #condition); \
            exit(1);                                                            \
        }                                                                       \
    } while (0)

static char *invoke(const char *operation, const char *request) {
    char *response = NULL;
    char *error = NULL;
    int status = czarlib_execute_json(operation, request, &response, &error);
    if (status != 0) {
        fprintf(stderr, "%s failed (%d): %s\n", operation, status,
                error ? error : "(no error message)");
        czarlib_string_free(error);
        exit(1);
    }
    REQUIRE(response != NULL);
    REQUIRE(error == NULL);
    return response;
}

static void expect_error(const char *operation, const char *request,
                         const char *message_fragment) {
    char *response = NULL;
    char *error = NULL;
    int status = czarlib_execute_json(operation, request, &response, &error);
    if (status != 1) {
        fprintf(stderr, "%s: expected error containing '%s', got status %d\n",
                operation, message_fragment, status);
        czarlib_string_free(response);
        czarlib_string_free(error);
        exit(1);
    }
    REQUIRE(response == NULL);
    REQUIRE(error != NULL);
    if (strstr(error, message_fragment) == NULL) {
        fprintf(stderr, "expected error containing '%s', got '%s'\n",
                message_fragment, error);
        exit(1);
    }
    czarlib_string_free(error);
}

static void write_file(const char *path, const void *contents, size_t size) {
    FILE *file = fopen(path, "wb");
    REQUIRE(file != NULL);
    REQUIRE(fwrite(contents, 1, size, file) == size);
    REQUIRE(fclose(file) == 0);
}

static void read_file(const char *path, void *contents, size_t size) {
    FILE *file = fopen(path, "rb");
    REQUIRE(file != NULL);
    REQUIRE(fread(contents, 1, size, file) == size);
    REQUIRE(fclose(file) == 0);
}

static void copy_file(const char *source, const char *destination) {
    FILE *input = fopen(source, "rb");
    FILE *output = fopen(destination, "wb");
    REQUIRE(input != NULL);
    REQUIRE(output != NULL);
    char buffer[8192];
    size_t count;
    while ((count = fread(buffer, 1, sizeof(buffer), input)) > 0) {
        REQUIRE(fwrite(buffer, 1, count, output) == count);
    }
    REQUIRE(!ferror(input));
    REQUIRE(fclose(input) == 0);
    REQUIRE(fclose(output) == 0);
}

static void require_same_file(const char *left_path, const char *right_path) {
    FILE *left = fopen(left_path, "rb");
    FILE *right = fopen(right_path, "rb");
    REQUIRE(left != NULL);
    REQUIRE(right != NULL);
    int left_byte;
    int right_byte;
    do {
        left_byte = fgetc(left);
        right_byte = fgetc(right);
        REQUIRE(left_byte == right_byte);
    } while (left_byte != EOF);
    REQUIRE(fclose(left) == 0);
    REQUIRE(fclose(right) == 0);
}

static void create_fixture(void) {
    REQUIRE(mkdir("input", 0700) == 0);
    REQUIRE(mkdir("input/nested", 0700) == 0);
    write_file("input/alpha.txt", "alpha contents", 14);
    const uint8_t bytes[128] = {
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
        16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
        32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47,
        48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
        64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
        80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95,
        96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111,
        112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127,
    };
    write_file("input/nested/beta.bin", bytes, sizeof(bytes));
    write_file("input/empty.txt", "", 0);
}

static void test_create_list_check_extract(void) {
    char *created = invoke(
        "create_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"input\"],\"block_size\":65536}");
    REQUIRE(strstr(created, "\"block_size\":65536") != NULL);
    czarlib_string_free(created);

    char *listing = invoke("list_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(listing, "\"path\":\"input/alpha.txt\"") != NULL);
    REQUIRE(strstr(listing, "\"size\":14") != NULL);
    REQUIRE(strstr(listing, "\"path\":\"input/nested\"") != NULL);
    REQUIRE(strstr(listing, "\"path\":\"input/empty.txt\"") != NULL);
    czarlib_string_free(listing);

    char *matches = invoke("grep_archive",
        "{\"archive\":\"sample.zar\",\"file_filter\":\"*.txt\",\"pattern\":\"alpha\"}");
    REQUIRE(strstr(matches, "\"path\":\"input/alpha.txt\"") != NULL);
    REQUIRE(strstr(matches, "\"is_match\":true") != NULL);
    czarlib_string_free(matches);

    char *report = invoke("check_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(report, "\"commits\":1") != NULL);
    REQUIRE(strstr(report, "\"logical_state_readable\":true") != NULL);
    REQUIRE(strstr(report, "\"encrypted_blocks\":0") != NULL);
    czarlib_string_free(report);

    char *info = invoke("info_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(info, "\"id\":\"00000001\"") != NULL);
    czarlib_string_free(info);

    char *plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"dry\",\"dry_run\":true}");
    REQUIRE(strstr(plan, "\"dry_run\":true") != NULL);
    REQUIRE(strstr(plan, "dry/input/alpha.txt") != NULL);
    REQUIRE(access("dry", F_OK) != 0);
    czarlib_string_free(plan);

    plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"restored\"}");
    czarlib_string_free(plan);
    char contents[14];
    read_file("restored/input/alpha.txt", contents, sizeof(contents));
    REQUIRE(memcmp(contents, "alpha contents", sizeof(contents)) == 0);
    uint8_t bytes[128];
    read_file("restored/input/nested/beta.bin", bytes, sizeof(bytes));
    for (unsigned index = 0; index < sizeof(bytes); ++index) {
        REQUIRE(bytes[index] == index);
    }
    REQUIRE(access("restored/input/empty.txt", F_OK) == 0);
}

static void test_custom_metadata(void) {
    char *created = invoke(
        "create_archive",
        "{\"archive\":\"metadata.zar\",\"paths\":[\"input/alpha.txt\"]}");
    czarlib_string_free(created);

    char *metadata = invoke(
        "read_custom_metadata",
        "{\"archive\":\"metadata.zar\"}");
    REQUIRE(strcmp(metadata, "{}") == 0);
    czarlib_string_free(metadata);

    char *updated = invoke(
        "update_custom_metadata",
        "{\"archive\":\"metadata.zar\",\"set\":{\"author\":\"Jane\","
        "\"revision\":3,\"ratio\":1.5}}");
    REQUIRE(strcmp(updated, "null") == 0);
    czarlib_string_free(updated);

    metadata = invoke(
        "read_custom_metadata",
        "{\"archive\":\"metadata.zar\"}");
    REQUIRE(strstr(metadata, "\"author\":\"Jane\"") != NULL);
    REQUIRE(strstr(metadata, "\"revision\":3") != NULL);
    REQUIRE(strstr(metadata, "\"ratio\":1.5") != NULL);
    czarlib_string_free(metadata);

    updated = invoke(
        "update_custom_metadata",
        "{\"archive\":\"metadata.zar\",\"set\":{\"revision\":4},"
        "\"remove\":[\"author\"]}");
    czarlib_string_free(updated);
    metadata = invoke(
        "read_custom_metadata",
        "{\"archive\":\"metadata.zar\"}");
    REQUIRE(strstr(metadata, "\"author\"") == NULL);
    REQUIRE(strstr(metadata, "\"revision\":4") != NULL);
    REQUIRE(strstr(metadata, "\"ratio\":1.5") != NULL);
    czarlib_string_free(metadata);

    char *report = invoke(
        "check_archive",
        "{\"archive\":\"metadata.zar\"}");
    REQUIRE(strstr(report, "\"commits\":3") != NULL);
    czarlib_string_free(report);
    expect_error(
        "update_custom_metadata",
        "{\"archive\":\"metadata.zar\",\"set\":{\"invalid\":true}}",
        "metadata values must");
    expect_error(
        "update_custom_metadata",
        "{\"archive\":\"metadata.zar\",\"set\":{\"zar.internal\":\"no\"}}",
        "zar.");
}

static void test_options_filters_and_atomic_failures(void) {
    write_file("keep.txt", "keep", 4);
    write_file("drop.bin", "drop", 4);
    expect_error(
        "create_archive",
        "{\"archive\":\"bad-size.zar\",\"paths\":[\"keep.txt\"],\"block_size\":1}",
        "block_size");
    expect_error(
        "create_archive",
        "{\"archive\":\"bad-level.zar\",\"paths\":[\"keep.txt\"],\"compression_level\":23}",
        "compression_level");

    char *created = invoke(
        "create_archive",
        "{\"archive\":\"filtered.zar\",\"paths\":[\"keep.txt\",\"drop.bin\"],"
        "\"block_size\":65536,\"include_files\":[\"*.txt\"]}");
    czarlib_string_free(created);
    char *listing = invoke("list_archive", "{\"archive\":\"filtered.zar\"}");
    REQUIRE(strstr(listing, "\"path\":\"keep.txt\"") != NULL);
    REQUIRE(strstr(listing, "\"path\":\"drop.bin\"") == NULL);
    czarlib_string_free(listing);

    expect_error(
        "create_archive",
        "{\"archive\":\"filtered.zar\",\"paths\":[\"keep.txt\"],\"block_size\":65536}",
        "already exists");
    created = invoke(
        "create_archive",
        "{\"archive\":\"filtered.zar\",\"paths\":[\"keep.txt\",\"drop.bin\"],"
        "\"block_size\":65536,\"overwrite\":true}");
    czarlib_string_free(created);
    listing = invoke("list_archive", "{\"archive\":\"filtered.zar\"}");
    REQUIRE(strstr(listing, "\"path\":\"drop.bin\"") != NULL);
    czarlib_string_free(listing);
}

static void test_add_replace_remove_and_to(void) {
    write_file("input/alpha.txt", "replaced", 8);
    write_file("input/nested/new.txt", "new", 3);
    char *added = invoke(
        "add_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"input/alpha.txt\","
        "\"input/nested/new.txt\"]}");
    czarlib_string_free(added);

    char *files = invoke("extract_archive_to_memory", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(files, "\"input/alpha.txt\":[114,101,112,108,97,99,101,100]") != NULL);
    REQUIRE(strstr(files, "\"input/nested/new.txt\":[110,101,119]") != NULL);
    czarlib_string_free(files);

    char *info = invoke("info_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(info, "\"id\":\"00000001\"") != NULL);
    czarlib_string_free(info);

    char *listing_to_commit = invoke(
        "list_archive",
        "{\"archive\":\"sample.zar\",\"to\":\"00000001\"}");
    REQUIRE(strstr(listing_to_commit, "input/nested/new.txt") == NULL);
    czarlib_string_free(listing_to_commit);
    expect_error(
        "list_archive",
        "{\"archive\":\"sample.zar\",\"to\":\"ffffffff\"}",
        "not found");

    copy_file("sample.zar", "sample-before-failed-remove.zar");
    expect_error(
        "remove_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"missing\"]}",
        "not found");
    require_same_file("sample.zar", "sample-before-failed-remove.zar");

    char *to_plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"to-limit\","
        "\"to\":\"00000001\",\"dry_run\":true}");
    REQUIRE(strstr(to_plan, "new.txt") == NULL);
    czarlib_string_free(to_plan);
    char *removed = invoke(
        "remove_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"input/nested\"]}");
    czarlib_string_free(removed);
    char *listing = invoke("list_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(listing, "input/nested") == NULL);
    REQUIRE(strstr(listing, "input/alpha.txt") != NULL);
    czarlib_string_free(listing);
    char *report = invoke("check_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(report, "\"commits\":3") != NULL);
    czarlib_string_free(report);
}

static void test_join_and_suffix_preservation(void) {
    write_file("input/one.txt", "one", 3);
    char *response = invoke(
        "add_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"input/one.txt\"]}");
    czarlib_string_free(response);
    write_file("input/two.txt", "two", 3);
    response = invoke(
        "add_archive",
        "{\"archive\":\"sample.zar\",\"paths\":[\"input/two.txt\"]}");
    czarlib_string_free(response);

    char *before = invoke("info_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(before, "\"id\":\"00000005\"") != NULL);
    czarlib_string_free(before);
    response = invoke(
        "join_archive",
        "{\"archive\":\"sample.zar\",\"from_id\":\"00000003\","
        "\"to_id\":\"00000004\"}");
    czarlib_string_free(response);
    char *after = invoke("info_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(after, "\"id\":\"00000005\"") != NULL);
    czarlib_string_free(after);
    char *listing = invoke("list_archive", "{\"archive\":\"sample.zar\"}");
    REQUIRE(strstr(listing, "input/one.txt") != NULL);
    REQUIRE(strstr(listing, "input/two.txt") != NULL);
    czarlib_string_free(listing);
}

static void test_undo_retains_first_commit(void) {
    write_file("undo-first.txt", "first", 5);
    write_file("undo-second.txt", "second", 6);
    char *response = invoke(
        "create_archive",
        "{\"archive\":\"undo.zar\",\"paths\":[\"undo-first.txt\"]}");
    czarlib_string_free(response);
    response = invoke(
        "add_archive",
        "{\"archive\":\"undo.zar\",\"paths\":[\"undo-second.txt\"]}");
    czarlib_string_free(response);
    response = invoke(
        "undo_archive",
        "{\"archive\":\"undo.zar\",\"commits\":1}");
    czarlib_string_free(response);
    char *report = invoke("check_archive", "{\"archive\":\"undo.zar\"}");
    REQUIRE(strstr(report, "\"commits\":1") != NULL);
    czarlib_string_free(report);
    expect_error(
        "undo_archive",
        "{\"archive\":\"undo.zar\",\"commits\":1}",
        "first commit must be retained");
}

static void test_remove_selected_commits(void) {
    write_file("selected-first.txt", "first", 5);
    write_file("selected-second.txt", "second", 6);
    char *response = invoke("create_archive",
        "{\"archive\":\"selected.zar\",\"paths\":[\"selected-first.txt\"]}");
    czarlib_string_free(response);
    response = invoke("add_archive",
        "{\"archive\":\"selected.zar\",\"paths\":[\"selected-second.txt\"]}");
    czarlib_string_free(response);
    const char *commits[] = {"00000002"};
    int validated = -1;
    char *error = NULL;
    REQUIRE(czarlib_remove_archive_commits("selected.zar", commits, 1,
        "selected-output.zar", NULL, NULL, 0, &validated, &error) == 0);
    REQUIRE(validated == 1 && error == NULL);
    response = invoke("check_archive", "{\"archive\":\"selected.zar\"}");
    REQUIRE(strstr(response, "\"commits\":2") != NULL);
    czarlib_string_free(response);
    response = invoke("check_archive", "{\"archive\":\"selected-output.zar\"}");
    REQUIRE(strstr(response, "\"commits\":1") != NULL);
    czarlib_string_free(response);
    commits[0] = "bad";
    REQUIRE(czarlib_remove_archive_commits("selected.zar", commits, 1,
        NULL, NULL, NULL, 0, &validated, &error) == 1);
    REQUIRE(validated == 0 && error != NULL);
    czarlib_string_free(error);
}

static int transport_read(void *context, unsigned char *buffer, size_t capacity, size_t *count) {
    FILE *file = context;
    *count = fread(buffer, 1, capacity > 3 ? 3 : capacity, file);
    return ferror(file) != 0;
}

static int transport_write(void *context, const unsigned char *buffer, size_t length, size_t *count) {
    FILE *file = context;
    *count = fwrite(buffer, 1, length > 3 ? 3 : length, file);
    return ferror(file) != 0;
}

static int transport_flush(void *context) {
    return fflush(context);
}

static int failing_flush(void *context) {
    (void)context;
    return 7;
}

static void test_compressed_transport(void) {
    FILE *file = tmpfile();
    REQUIRE(file != NULL);
    czarlib_stream transport = {file, transport_read, transport_write, NULL};
    czarlib_compressed_stream *handle = NULL;
    czarlib_stream_block_id first, next, read_id;
    int present = 0;
    char *error = NULL;
    size_t count = 0;
    unsigned char buffer[10];
    REQUIRE(czarlib_compressed_stream_new(&transport, transport_flush, 0,
        NULL, NULL, &handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_write(handle, (const unsigned char *)"first", 5,
        &count, &error) == 0 && count == 5);
    REQUIRE(czarlib_compressed_stream_flush(handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_block_id(handle, 0, &first, &present, &error) == 0);
    REQUIRE(present && first.block_index == 0);
    REQUIRE(czarlib_compressed_stream_block_id(handle, 2, &next, &present, &error) == 0);
    REQUIRE(present && next.block_index == 1 && memcmp(first.stream_id, next.stream_id, 16) == 0);
    czarlib_compressed_stream_free(handle);
    REQUIRE(czarlib_compressed_stream_new(&transport, transport_flush, 0,
        &next, NULL, &handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_write(handle, (const unsigned char *)"second", 6,
        &count, &error) == 0 && count == 6);
    REQUIRE(czarlib_compressed_stream_flush(handle, &error) == 0);
    czarlib_compressed_stream_free(handle);

    rewind(file);
    REQUIRE(czarlib_compressed_stream_new(&transport, transport_flush, 0,
        NULL, NULL, &handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_read(handle, buffer, 2, &count, &error) == 0);
    REQUIRE(count == 2 && memcmp(buffer, "fi", 2) == 0);
    REQUIRE(czarlib_compressed_stream_block_id(handle, 1, &read_id, &present, &error) == 0 && !present);
    REQUIRE(czarlib_compressed_stream_read(handle, buffer, sizeof(buffer), &count, &error) == 0);
    REQUIRE(count == 3 && memcmp(buffer, "rst", 3) == 0);
    REQUIRE(czarlib_compressed_stream_block_id(handle, 1, &read_id, &present, &error) == 0);
    REQUIRE(present && read_id.block_index == first.block_index
        && memcmp(read_id.stream_id, first.stream_id, 16) == 0);
    czarlib_compressed_stream_free(handle);
    REQUIRE(czarlib_compressed_stream_new(&transport, transport_flush, 0,
        NULL, &next, &handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_read(handle, buffer, sizeof(buffer), &count, &error) == 0);
    REQUIRE(count == 6 && memcmp(buffer, "second", 6) == 0);
    czarlib_compressed_stream_free(handle);

    REQUIRE(czarlib_compressed_stream_new(&transport, failing_flush, 0,
        NULL, NULL, &handle, &error) == 0);
    REQUIRE(czarlib_compressed_stream_flush(handle, &error) == 1);
    REQUIRE(error != NULL && strstr(error, "flush callback failed") != NULL);
    czarlib_string_free(error);
    czarlib_compressed_stream_free(handle);
    REQUIRE(fclose(file) == 0);
}

static void test_encrypt_decrypt_commit_range(void) {
    write_file("transform-first.txt", "first", 5);
    write_file("transform-second.txt", "second", 6);
    char *response = invoke(
        "create_archive",
        "{\"archive\":\"transform.zar\",\"paths\":[\"transform-first.txt\"]}");
    czarlib_string_free(response);
    response = invoke(
        "add_archive",
        "{\"archive\":\"transform.zar\",\"paths\":[\"transform-second.txt\"]}");
    czarlib_string_free(response);
    response = invoke(
        "encrypt_archive_commits",
        "{\"archive\":\"transform.zar\",\"from_id\":\"00000002\","
        "\"to_id\":\"00000002\",\"output\":\"transform-copy.zar\","
        "\"new_password\":\"new-password\",\"aead\":\"chacha20-poly1305\","
        "\"encryption_scope\":\"header-and-data\",\"strict\":true}");
    czarlib_string_free(response);

    char *info = invoke("info_archive", "{\"archive\":\"transform-copy.zar\"}");
    REQUIRE(strstr(info, "\"header_encrypted\":true") != NULL);
    REQUIRE(strstr(info, "\"data_encrypted\":true") != NULL);
    czarlib_string_free(info);
    char *report = invoke(
        "check_archive",
        "{\"archive\":\"transform-copy.zar\",\"password\":\"new-password\"}");
    REQUIRE(strstr(report, "\"commits\":2") != NULL);
    czarlib_string_free(report);

    response = invoke(
        "decrypt_archive_commits",
        "{\"archive\":\"transform-copy.zar\",\"from_id\":\"00000002\","
        "\"to_id\":\"00000002\",\"password\":\"new-password\","
        "\"strict\":true}");
    czarlib_string_free(response);
    info = invoke("info_archive", "{\"archive\":\"transform-copy.zar\"}");
    REQUIRE(strstr(info, "\"header_encrypted\":true") == NULL);
    REQUIRE(strstr(info, "\"data_encrypted\":true") == NULL);
    czarlib_string_free(info);
}

static void test_extract_policies_memory_and_encryption(void) {
    REQUIRE(mkdir("existing", 0700) == 0);
    REQUIRE(mkdir("existing/input", 0700) == 0);
    write_file("existing/input/alpha.txt", "keep existing", 13);
    expect_error(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"existing\"}",
        "already exists");

    char *plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"existing\","
        "\"existing\":\"skip\"}");
    czarlib_string_free(plan);
    char contents[13];
    read_file("existing/input/alpha.txt", contents, sizeof(contents));
    REQUIRE(memcmp(contents, "keep existing", sizeof(contents)) == 0);
    plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"existing\","
        "\"existing\":\"overwrite\"}");
    czarlib_string_free(plan);
    read_file("existing/input/alpha.txt", contents, 8);
    REQUIRE(memcmp(contents, "replaced", 8) == 0);

    plan = invoke(
        "extract_archive",
        "{\"archive\":\"sample.zar\",\"destination\":\"filtered-dry\","
        "\"dry_run\":true,\"include_files\":[\"*.txt\"]}");
    REQUIRE(strstr(plan, "input/alpha.txt") != NULL);
    REQUIRE(strstr(plan, "beta.bin") == NULL);
    czarlib_string_free(plan);

    char *memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"sample.zar\",\"offset\":1,\"size_limit\":3,"
        "\"include_files\":[\"*.txt\"],\"exclude_files\":[\"input/empty.txt\"]}");
    REQUIRE(strstr(memory, "\"input/alpha.txt\":[101,112,108]") != NULL);
    czarlib_string_free(memory);
    memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"sample.zar\",\"offset\":1000}");
    REQUIRE(strstr(memory, "\"input/alpha.txt\":[]") != NULL);
    REQUIRE(strstr(memory, "\"input/empty.txt\":[]") != NULL);
    czarlib_string_free(memory);

    char *encrypted = invoke(
        "create_archive",
        "{\"archive\":\"encrypted.zar\",\"paths\":[\"input/alpha.txt\"],"
        "\"block_size\":65536,\"password\":\"secret\"}");
    czarlib_string_free(encrypted);
    char *checked = invoke(
        "check_archive",
        "{\"archive\":\"encrypted.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(checked, "\"commits\":1") != NULL);
    czarlib_string_free(checked);
    char *unlocked_list = invoke(
        "list_archive",
        "{\"archive\":\"encrypted.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(unlocked_list, "input/alpha.txt") != NULL);
    czarlib_string_free(unlocked_list);
    char *unlocked_memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"encrypted.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(unlocked_memory, "\"input/alpha.txt\":[114,101,112,108,97,99,101,100]") != NULL);
    czarlib_string_free(unlocked_memory);
    expect_error(
        "check_archive",
        "{\"archive\":\"encrypted.zar\",\"password\":\"wrong\"}",
        "authentication");
    plan = invoke(
        "extract_archive",
        "{\"archive\":\"encrypted.zar\",\"destination\":\"locked\"}");
    REQUIRE(strstr(plan, "\"files\":[]") != NULL);
    czarlib_string_free(plan);
    REQUIRE(access("locked/input/alpha.txt", F_OK) != 0);
    char *locked_list = invoke("list_archive", "{\"archive\":\"encrypted.zar\"}");
    REQUIRE(strcmp(locked_list, "[]") == 0);
    czarlib_string_free(locked_list);
    char *locked_memory = invoke("extract_archive_to_memory", "{\"archive\":\"encrypted.zar\"}");
    REQUIRE(strcmp(locked_memory, "{}") == 0);
    czarlib_string_free(locked_memory);
    copy_file("encrypted.zar", "encrypted-before-failed-add.zar");
    expect_error(
        "add_archive",
        "{\"archive\":\"encrypted.zar\",\"paths\":[\"keep.txt\"]}",
        "encrypted");
    require_same_file("encrypted.zar", "encrypted-before-failed-add.zar");

    char *added = invoke(
        "add_archive",
        "{\"archive\":\"encrypted.zar\",\"paths\":[\"keep.txt\"],"
        "\"passwords\":{\"00000001\":\"secret\"}}");
    czarlib_string_free(added);
    char *partial_memory = invoke("extract_archive_to_memory", "{\"archive\":\"encrypted.zar\"}");
    REQUIRE(strcmp(partial_memory, "{\"keep.txt\":[107,101,101,112]}") == 0);
    czarlib_string_free(partial_memory);
    plan = invoke("extract_archive",
                  "{\"archive\":\"encrypted.zar\",\"destination\":\"partial\"}");
    REQUIRE(strstr(plan, "partial/keep.txt") != NULL);
    REQUIRE(strstr(plan, "input/alpha.txt") == NULL);
    czarlib_string_free(plan);
    char partial_contents[4];
    read_file("partial/keep.txt", partial_contents, sizeof(partial_contents));
    REQUIRE(memcmp(partial_contents, "keep", sizeof(partial_contents)) == 0);
    REQUIRE(access("partial/input/alpha.txt", F_OK) != 0);
    unlocked_memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"encrypted.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(unlocked_memory, "\"input/alpha.txt\":[114,101,112,108,97,99,101,100]") != NULL);
    REQUIRE(strstr(unlocked_memory, "\"keep.txt\":[107,101,101,112]") != NULL);
    czarlib_string_free(unlocked_memory);

    encrypted = invoke(
        "create_archive",
        "{\"archive\":\"chacha.zar\",\"paths\":[\"input/alpha.txt\"],"
        "\"block_size\":65536,\"password\":\"secret\","
        "\"aead\":\"chacha20-poly1305\"}");
    REQUIRE(strstr(encrypted, "\"aead\":\"chacha20-poly1305\"") != NULL);
    czarlib_string_free(encrypted);
    checked = invoke(
        "check_archive",
        "{\"archive\":\"chacha.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(checked, "\"commits\":1") != NULL);
    czarlib_string_free(checked);
    unlocked_memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"chacha.zar\",\"password\":\"secret\"}");
    REQUIRE(strstr(unlocked_memory, "\"input/alpha.txt\":[114,101,112,108,97,99,101,100]") != NULL);
    czarlib_string_free(unlocked_memory);
    plan = invoke(
        "extract_archive",
        "{\"archive\":\"chacha.zar\",\"destination\":\"chacha-restored\","
        "\"password\":\"secret\"}");
    czarlib_string_free(plan);
    char chacha_contents[8];
    read_file("chacha-restored/input/alpha.txt", chacha_contents, sizeof(chacha_contents));
    REQUIRE(memcmp(chacha_contents, "replaced", sizeof(chacha_contents)) == 0);

    encrypted = invoke(
        "add_archive",
        "{\"archive\":\"chacha.zar\",\"paths\":[\"input/alpha.txt\"],"
        "\"block_size\":65536,\"password\":\"second-secret\","
        "\"passwords\":{\"00000001\":\"secret\"},"
        "\"aead\":\"aes-256-gcm\",\"encryption_scope\":\"data\"}");
    czarlib_string_free(encrypted);
    expect_error(
        "extract_archive",
        "{\"archive\":\"chacha.zar\",\"destination\":\"data-locked\"}",
        "password");
    REQUIRE(access("data-locked/input/alpha.txt", F_OK) != 0);
    unlocked_memory = invoke(
        "extract_archive_to_memory",
        "{\"archive\":\"chacha.zar\",\"passwords\":{"
        "\"00000001\":\"secret\",\"00000002\":\"second-secret\"}}");
    REQUIRE(strstr(unlocked_memory, "\"input/alpha.txt\":[114,101,112,108,97,99,101,100]") != NULL);
    czarlib_string_free(unlocked_memory);
    char *info = invoke("info_archive", "{\"archive\":\"chacha.zar\"}");
    REQUIRE(strstr(info, "\"data_encrypted\":true") != NULL);
    czarlib_string_free(info);
}

struct thread_args {
    unsigned index;
};

static void *concurrent_worker(void *opaque) {
    struct thread_args *args = opaque;
    char source[64];
    char archive[64];
    char create_request[256];
    char check_request[128];
    char memory_request[128];
    char contents[32];
    (void)snprintf(source, sizeof(source), "thread-%u.bin", args->index);
    (void)snprintf(archive, sizeof(archive), "thread-%u.zar", args->index);
    (void)snprintf(contents, sizeof(contents), "payload-%u", args->index);
    write_file(source, contents, strlen(contents));
    (void)snprintf(create_request, sizeof(create_request),
                   "{\"archive\":\"%s\",\"paths\":[\"%s\"],\"block_size\":65536}",
                   archive, source);
    (void)snprintf(check_request, sizeof(check_request), "{\"archive\":\"%s\"}", archive);
    (void)snprintf(memory_request, sizeof(memory_request), "{\"archive\":\"%s\"}", archive);
    char *response = invoke("create_archive", create_request);
    czarlib_string_free(response);
    response = invoke("check_archive", check_request);
    REQUIRE(strstr(response, "\"commits\":1") != NULL);
    czarlib_string_free(response);
    response = invoke("extract_archive_to_memory", memory_request);
    char expected[160];
    int used = snprintf(expected, sizeof(expected), "\"%s\":[", source);
    REQUIRE(used > 0);
    size_t expected_length = (size_t)used;
    for (size_t index = 0; index < strlen(contents); ++index) {
        used = snprintf(expected + expected_length, sizeof(expected) - expected_length,
                        "%s%u", index ? "," : "", (unsigned char)contents[index]);
        REQUIRE(used > 0);
        expected_length += (size_t)used;
    }
    REQUIRE(expected_length + 2 < sizeof(expected));
    memcpy(expected + expected_length, "]", 2);
    REQUIRE(strstr(response, expected) != NULL);
    czarlib_string_free(response);
    return NULL;
}

static void test_concurrent_calls(void) {
    pthread_t threads[4];
    struct thread_args args[4];
    for (unsigned index = 0; index < 4; ++index) {
        args[index].index = index;
        REQUIRE(pthread_create(&threads[index], NULL, concurrent_worker, &args[index]) == 0);
    }
    for (unsigned index = 0; index < 4; ++index) {
        REQUIRE(pthread_join(threads[index], NULL) == 0);
    }
}

int main(void) {
    char temporary[] = "/tmp/czarlib-test-XXXXXX";
    REQUIRE(mkdtemp(temporary) != NULL);
    REQUIRE(chdir(temporary) == 0);
    create_fixture();
    test_create_list_check_extract();
    test_custom_metadata();
    test_options_filters_and_atomic_failures();
    test_add_replace_remove_and_to();
    test_join_and_suffix_preservation();
    test_undo_retains_first_commit();
    test_remove_selected_commits();
    test_compressed_transport();
    test_encrypt_decrypt_commit_range();
    test_extract_policies_memory_and_encryption();
    test_concurrent_calls();
    puts("czarlib C API tests passed");
    return 0;
}

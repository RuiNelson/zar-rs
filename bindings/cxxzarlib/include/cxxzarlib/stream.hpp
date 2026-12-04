#ifndef CXXZARLIB_STREAM_HPP
#define CXXZARLIB_STREAM_HPP

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <iosfwd>
#include <memory>
#include <string>
#include <vector>

namespace cxxzarlib {

struct StreamInput {
    std::string path;
    std::reference_wrapper<std::istream> reader;

    StreamInput(std::string path, std::istream &reader);
};

// The archive must initially be empty, seekable, and not opened in append mode.
void create_archive_from_readers(
    std::ostream &archive, const std::vector<StreamInput> &inputs,
    const std::string &options_json = "{}");

// The archive must be seekable and start at offset zero.
std::uint64_t extract_single_file_to_writer(
    std::istream &archive, const std::string &path, std::ostream &output,
    const std::string &options_json = "{}");

struct StreamBlockId {
    std::array<std::uint8_t, 16> stream_id;
    std::uint32_t block_index;
};

// The referenced streams must outlive this object. Calls must be serialized.
class CompressedStream {
public:
    CompressedStream(std::istream *input, std::ostream *output, bool legacy = false,
                     const StreamBlockId *next_write = nullptr,
                     const StreamBlockId *next_read = nullptr);
    ~CompressedStream();
    CompressedStream(const CompressedStream &) = delete;
    CompressedStream &operator=(const CompressedStream &) = delete;

    std::size_t read(void *buffer, std::size_t capacity);
    std::size_t write(const void *buffer, std::size_t length);
    void flush();
    bool last_written_block(StreamBlockId &id) const;
    bool last_read_block(StreamBlockId &id) const;
    bool next_write_block(StreamBlockId &id) const;

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
    bool block_id(int which, StreamBlockId &id) const;
};

} // namespace cxxzarlib

#endif

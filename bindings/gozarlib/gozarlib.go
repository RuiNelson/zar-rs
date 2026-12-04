package gozarlib

/*
#cgo CFLAGS: -I${SRCDIR}/../czarlib/include
#cgo LDFLAGS: -L${SRCDIR}/../../target/debug -lczarlib
#cgo linux LDFLAGS: -Wl,-rpath,${SRCDIR}/../../target/debug
#cgo darwin LDFLAGS: -Wl,-rpath,${SRCDIR}/../../target/debug
#include <stdlib.h>
#include "czarlib.h"
*/
import "C"

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"unicode/utf8"
	"unsafe"
)

// ExecuteJSON sends a JSON object to a named archive operation and returns its
// JSON response. requestJSON must be UTF-8 encoded JSON. The operation must not
// contain a NUL byte.
func ExecuteJSON(operation string, requestJSON []byte) (json.RawMessage, error) {
	if operation == "" {
		return nil, errors.New("operation must not be empty")
	}
	if strings.IndexByte(operation, 0) >= 0 {
		return nil, errors.New("operation must not contain NUL")
	}
	if !utf8.ValidString(operation) || !utf8.Valid(requestJSON) {
		return nil, errors.New("operation and request must be UTF-8")
	}
	if !json.Valid(requestJSON) {
		return nil, errors.New("request must be valid JSON")
	}
	trimmed := bytes.TrimSpace(requestJSON)
	if len(trimmed) == 0 || trimmed[0] != '{' {
		return nil, errors.New("request JSON must be an object")
	}

	cOperation := C.CString(operation)
	defer C.free(unsafe.Pointer(cOperation))
	cRequest := C.CString(string(requestJSON))
	defer C.free(unsafe.Pointer(cRequest))

	var response *C.char
	var message *C.char
	status := C.czarlib_execute_json(
		cOperation,
		cRequest,
		&response,
		&message,
	)
	if response != nil {
		defer C.czarlib_string_free(response)
	}
	if message != nil {
		defer C.czarlib_string_free(message)
	}

	switch status {
	case 0:
		if response == nil {
			return nil, errors.New("czarlib returned success without a response")
		}
		result := C.GoString(response)
		if !json.Valid([]byte(result)) {
			return nil, errors.New("czarlib returned invalid JSON")
		}
		return json.RawMessage(result), nil
	case 1:
		if message == nil {
			return nil, errors.New("czarlib operation failed without an error message")
		}
		return nil, errors.New(C.GoString(message))
	case 2:
		return nil, errors.New("czarlib rejected its arguments or could not allocate output")
	case 3:
		if message != nil {
			return nil, fmt.Errorf("czarlib caught a Rust panic: %s", C.GoString(message))
		}
		return nil, errors.New("czarlib caught a Rust panic")
	default:
		return nil, fmt.Errorf("czarlib returned unknown status %d", int(status))
	}
}

func execute(operation string, request any) (json.RawMessage, error) {
	encoded, err := json.Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encode %s request: %w", operation, err)
	}
	return ExecuteJSON(operation, encoded)
}

// CreateArchive creates a new archive. Request fields match the czarlib
// create_archive JSON request.
func CreateArchive(request any) (json.RawMessage, error) {
	return execute("create_archive", request)
}

// AddArchive appends a commit. Request fields match the czarlib add_archive
// JSON request.
func AddArchive(request any) (json.RawMessage, error) {
	return execute("add_archive", request)
}

// RemoveArchive appends tombstones for archive-relative paths.
func RemoveArchive(request any) (json.RawMessage, error) {
	return execute("remove_archive", request)
}

// ReadCustomMetadata returns the effective archive-level metadata map.
func ReadCustomMetadata(request any) (json.RawMessage, error) {
	return execute("read_custom_metadata", request)
}

// UpdateCustomMetadata sets and/or removes archive-level metadata keys.
func UpdateCustomMetadata(request any) (json.RawMessage, error) {
	return execute("update_custom_metadata", request)
}

// JoinArchive compacts the requested inclusive commit range.
func JoinArchive(request any) (json.RawMessage, error) {
	return execute("join_archive", request)
}

// UndoArchive removes trailing commits while retaining the first commit.
func UndoArchive(request any) (json.RawMessage, error) {
	return execute("undo_archive", request)
}

// RemoveCommitsOptions supplies optional output and passwords for retained commits.
type RemoveCommitsOptions struct {
	Output    *string           `json:"output,omitempty"`
	Password  *string           `json:"password,omitempty"`
	Passwords map[string]string `json:"passwords,omitempty"`
}

// RemoveArchiveCommits removes selected commits and reports whether all retained
// headers were replay-validated. A nil output replaces the source archive.
func RemoveArchiveCommits(archive string, commits []string, options RemoveCommitsOptions) (bool, error) {
	request := struct {
		Archive string   `json:"archive"`
		Commits []string `json:"commits"`
		RemoveCommitsOptions
	}{archive, commits, options}
	response, err := execute("remove_archive_commits", request)
	if err != nil {
		return false, err
	}
	var result struct {
		ReplayValidated *bool `json:"replay_validated"`
	}
	if err := json.Unmarshal(response, &result); err != nil {
		return false, fmt.Errorf("decode remove_archive_commits response: %w", err)
	}
	if result.ReplayValidated == nil {
		return false, errors.New("remove_archive_commits response missing replay_validated")
	}
	return *result.ReplayValidated, nil
}

// EncryptArchiveCommits encrypts or re-encrypts an inclusive commit range.
func EncryptArchiveCommits(request any) (json.RawMessage, error) {
	return execute("encrypt_archive_commits", request)
}

// DecryptArchiveCommits decrypts an inclusive commit range.
func DecryptArchiveCommits(request any) (json.RawMessage, error) {
	return execute("decrypt_archive_commits", request)
}

// CheckArchive validates archive framing and readable content.
func CheckArchive(request any) (json.RawMessage, error) {
	return execute("check_archive", request)
}

// InfoArchive returns commit and archive information.
func InfoArchive(request any) (json.RawMessage, error) {
	return execute("info_archive", request)
}

// CrossCommitReferences returns file references between commits.
func CrossCommitReferences(request any) (json.RawMessage, error) {
	return execute("cross_commit_references", request)
}

// ListArchive returns the effective archive table of contents.
func ListArchive(request any) (json.RawMessage, error) {
	return execute("list_archive", request)
}

// DiffArchive compares two archive commit snapshots.
func DiffArchive(request any) (json.RawMessage, error) {
	return execute("diff_archive", request)
}

// UpdateCommitDetails changes or removes the name and description of a commit.
func UpdateCommitDetails(request any) (json.RawMessage, error) {
	return execute("update_commit_details", request)
}

// GrepArchive searches selected archive files for a regular expression.
func GrepArchive(request any) (json.RawMessage, error) {
	return execute("grep_archive", request)
}

// ExtractArchive extracts selected files to a destination directory.
func ExtractArchive(request any) (json.RawMessage, error) {
	return execute("extract_archive", request)
}

// ExtractArchiveToMemory returns selected file contents as JSON byte arrays.
func ExtractArchiveToMemory(request any) (json.RawMessage, error) {
	return execute("extract_archive_to_memory", request)
}

import sys
import sysconfig
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

import pyzarlib


def test_commit_details_create_update_remove(tmp_path: Path) -> None:
    source = tmp_path / "input.txt"
    archive = tmp_path / "details.zar"
    source.write_text("data")
    pyzarlib.create_archive(archive, [source], commit_name="first", commit_description="initial")
    assert pyzarlib.info_archive(archive)[0]["name"] == "first"
    pyzarlib.update_commit_details(archive, "00000001", name="changed", remove_description=True)
    info = pyzarlib.info_archive(archive)[0]
    assert info["name"] == "changed"
    assert info["description"] is None
    with pytest.raises(ValueError):
        pyzarlib.update_commit_details(archive, "00000001", name="x", remove_name=True)


def test_commit_selection_for_list_and_extraction(tmp_path: Path) -> None:
    first = tmp_path / "first"
    second = tmp_path / "second"
    archive = tmp_path / "archive.zar"
    first.write_bytes(b"same")
    second.write_bytes(b"same")
    pyzarlib.create_archive(archive, [first], commit_name="first")
    pyzarlib.add_archive(archive, [second], commit_name="backup_1")
    for index, selection in enumerate((
        {"from_commit": "00000002", "to": "00000002"},
        {"commit_names": ["backup_*"]},
    )):
        assert [entry["path"] for entry in pyzarlib.list_archive(archive, **selection)] == ["second"]
        assert pyzarlib.extract_archive_to_memory(archive, **selection) == {"second": b"same"}
        destination = tmp_path / str(index)
        pyzarlib.extract_archive(archive, destination, **selection)
        assert (destination / "second").read_bytes() == b"same"
        assert not (destination / "first").exists()
    with pytest.raises(RuntimeError):
        pyzarlib.list_archive(archive, from_commit="00000001", commit_names=["*"])


def test_diff_archive_returns_directional_size_maps(tmp_path: Path) -> None:
    source = tmp_path / "input.txt"
    archive = tmp_path / "diff.zar"
    source.write_bytes(b"old")
    pyzarlib.create_archive(archive, [source])
    source.write_bytes(b"newer")
    pyzarlib.add_archive(archive, [source])
    assert pyzarlib.diff_archive(archive, "00000001", "00000002") == {
        "added": {},
        "removed": {},
        "changed": {"input.txt": {"old_size": 3, "new_size": 5}},
    }
    assert pyzarlib.diff_archive(archive, "00000002", "00000001")["changed"] == {
        "input.txt": {"old_size": 5, "new_size": 3}
    }
    with pytest.raises(RuntimeError):
        pyzarlib.diff_archive(archive, "00000001", "ffffffff")


def test_grep_preserves_bytes_and_context(tmp_path: Path) -> None:
    source = tmp_path / "input.txt"
    source.write_bytes(b"before\n\xffmatch\nafter\n")
    archive = tmp_path / "grep.zar"
    pyzarlib.create_archive(archive, [source])
    assert pyzarlib.grep_archive(archive, "*.txt", "match", before=1, after=1) == [
        {"path": "input.txt", "lines": [
            {"line_number": 1, "bytes": b"before", "is_match": False},
            {"line_number": 2, "bytes": b"\xffmatch", "is_match": True},
            {"line_number": 3, "bytes": b"after", "is_match": False},
        ]}
    ]
    assert pyzarlib.grep_archive(archive, "*.bin", "match") == []
    with pytest.raises(RuntimeError):
        pyzarlib.grep_archive(archive, "*", "(")

    encrypted = tmp_path / "encrypted.zar"
    pyzarlib.create_archive(encrypted, [source], password=b"secret")
    with pytest.raises(RuntimeError):
        pyzarlib.grep_archive(encrypted, "*", "match")
    assert pyzarlib.grep_archive(
        encrypted, "*", "match", passwords={"00000001": b"secret"}
    )[0]["lines"][0]["bytes"] == b"\xffmatch"


def test_cross_commit_references_and_info_counts(tmp_path: Path) -> None:
    first = tmp_path / "first.txt"
    duplicate = tmp_path / "duplicate.txt"
    first.write_bytes(b"identical content")
    duplicate.write_bytes(b"identical content")
    archive = tmp_path / "archive.zar"
    pyzarlib.create_archive(archive, [first])
    pyzarlib.add_archive(archive, [duplicate])
    assert pyzarlib.cross_commit_references(archive) == [
        {"referencing_commit": "00000002", "source_commit": "00000001", "path": "duplicate.txt"}
    ]
    assert [commit["cross_commit_reference_count"] for commit in pyzarlib.info_archive(archive)] == [0, 1]


def test_timestamp_keyword_options(tmp_path: Path) -> None:
    first = tmp_path / "first.txt"
    second = tmp_path / "second.txt"
    first.write_text("first", encoding="utf-8")
    second.write_text("second", encoding="utf-8")
    archive = tmp_path / "timestamps.zar"
    pyzarlib.create_archive(archive, [first], save_modification_time=True, save_access_time=True)
    pyzarlib.add_archive(archive, [second], save_modification_time=True, save_access_time=True)
    with pytest.raises(TypeError):
        pyzarlib.create_archive(tmp_path / "old.zar", [first], save_dates=True)
    assert len(pyzarlib.info_archive(archive)) == 2
    created_archive = tmp_path / "created.zar"
    try:
        pyzarlib.create_archive(created_archive, [first], save_creation_time=True)
    except RuntimeError as error:
        assert "creation time unavailable" in str(error)
        assert not created_archive.exists()
    else:
        pyzarlib.add_archive(created_archive, [second], save_creation_time=True)


def create_sample_archive(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    monkeypatch.chdir(tmp_path)
    (tmp_path / "input" / "nested").mkdir(parents=True)
    (tmp_path / "input" / "alpha.txt").write_bytes(b"alpha contents")
    (tmp_path / "input" / "nested" / "beta.bin").write_bytes(bytes(range(128)))
    (tmp_path / "input" / "empty.txt").write_bytes(b"")
    archive = tmp_path / "sample.zar"
    pyzarlib.create_archive(
        archive,
        [Path("input")],
        block_size=64 * 1024,
    )
    return archive


def test_create_list_check_and_extract_round_trip(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)

    entries = {entry["path"]: entry for entry in pyzarlib.list_archive(archive)}
    assert entries["input/alpha.txt"]["type"] == "file"
    assert entries["input/alpha.txt"]["size"] == len(b"alpha contents")
    assert entries["input/nested"]["type"] == "directory"
    assert entries["input/empty.txt"]["size"] == 0

    report = pyzarlib.check_archive(archive)
    assert report["commits"] == 1
    assert report["logical_state_readable"] is True
    assert report["encrypted_blocks"] == 0
    assert len(pyzarlib.info_archive(archive)) == 1

    plan = pyzarlib.extract_archive(archive, tmp_path / "dry", dry_run=True)
    assert plan["dry_run"] is True
    assert {Path(item["path"]).name for item in plan["files"]} == {
        "alpha.txt",
        "beta.bin",
        "empty.txt",
    }
    assert not (tmp_path / "dry").exists()

    destination = tmp_path / "restored"
    pyzarlib.extract_archive(archive, destination)
    assert (destination / "input" / "alpha.txt").read_bytes() == b"alpha contents"
    assert (destination / "input" / "nested" / "beta.bin").read_bytes() == bytes(
        range(128)
    )
    assert (destination / "input" / "empty.txt").read_bytes() == b""


def test_create_rejects_invalid_encoding_options(tmp_path: Path) -> None:
    source = tmp_path / "source.txt"
    source.write_text("data", encoding="utf-8")

    with pytest.raises(ValueError, match="block_size"):
        pyzarlib.create_archive(tmp_path / "bad-size.zar", [source], block_size=1)
    with pytest.raises(ValueError, match="compression_level"):
        pyzarlib.create_archive(
            tmp_path / "bad-level.zar",
            [source],
            compression_level=23,
        )


def test_create_overwrite_and_input_filters(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.chdir(tmp_path)
    source = tmp_path / "input"
    source.mkdir()
    (source / "keep.txt").write_text("keep", encoding="utf-8")
    (source / "drop.bin").write_bytes(b"drop")
    archive = tmp_path / "filtered.zar"

    pyzarlib.create_archive(
        archive,
        [Path("input")],
        include_files=["*.txt"],
        block_size=64 * 1024,
    )
    assert {entry["path"] for entry in pyzarlib.list_archive(archive)} == {
        "input",
        "input/keep.txt",
    }

    with pytest.raises(RuntimeError):
        pyzarlib.create_archive(archive, [Path("input")], block_size=64 * 1024)
    pyzarlib.create_archive(
        archive,
        [Path("input")],
        overwrite=True,
        block_size=64 * 1024,
    )
    assert {entry["path"] for entry in pyzarlib.list_archive(archive)} == {
        "input",
        "input/keep.txt",
        "input/drop.bin",
    }


def test_add_replaces_files_and_remove_tombstones(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    replacement = tmp_path / "input" / "alpha.txt"
    replacement.write_bytes(b"replaced")
    added = tmp_path / "input" / "nested" / "new.txt"
    added.write_bytes(b"new")

    pyzarlib.add_archive(archive, [Path("input/alpha.txt"), Path("input/nested/new.txt")])
    assert pyzarlib.extract_archive_to_memory(archive)["input/alpha.txt"] == b"replaced"
    assert pyzarlib.extract_archive_to_memory(archive)["input/nested/new.txt"] == b"new"

    pyzarlib.remove_archive(archive, ["input/nested"])
    paths = {entry["path"] for entry in pyzarlib.list_archive(archive)}
    assert "input/nested" not in paths
    assert "input/nested/beta.bin" not in paths
    assert "input/nested/new.txt" not in paths
    assert pyzarlib.check_archive(archive)["commits"] == 3


def test_undo_removes_trailing_commits_but_retains_first(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    added = tmp_path / "later.txt"
    added.write_text("later", encoding="utf-8")
    pyzarlib.add_archive(archive, [added])
    assert pyzarlib.check_archive(archive)["commits"] == 2

    pyzarlib.undo_archive(archive, 1)

    assert pyzarlib.check_archive(archive)["commits"] == 1
    assert "input/alpha.txt" in {
        entry["path"] for entry in pyzarlib.list_archive(archive)
    }
    assert "later.txt" not in {
        entry["path"] for entry in pyzarlib.list_archive(archive)
    }
    with pytest.raises(RuntimeError, match="first commit must be retained"):
        pyzarlib.undo_archive(archive, 1)
    with pytest.raises(RuntimeError, match="greater than zero"):
        pyzarlib.undo_archive(archive, 0)

def test_remove_selected_commits_to_output(tmp_path: Path) -> None:
    first = tmp_path / "first"
    second = tmp_path / "second"
    archive = tmp_path / "source.zar"
    output = tmp_path / "output.zar"
    first.write_bytes(b"first")
    second.write_bytes(b"second")
    pyzarlib.create_archive(archive, [first])
    pyzarlib.add_archive(archive, [second])
    assert pyzarlib.remove_archive_commits(archive, ["00000002"], output=output)
    assert pyzarlib.check_archive(archive)["commits"] == 2
    assert pyzarlib.check_archive(output)["commits"] == 1
    with pytest.raises(RuntimeError):
        pyzarlib.remove_archive_commits(archive, ["bad"])


def test_add_and_remove_failures_leave_archive_unchanged(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    before = archive.read_bytes()
    added = tmp_path / "extra.txt"
    added.write_text("extra", encoding="utf-8")

    with pytest.raises(RuntimeError):
        pyzarlib.remove_archive(archive, ["not-in-archive"])
    assert archive.read_bytes() == before

    encrypted = tmp_path / "encrypted.zar"
    pyzarlib.create_archive(
        encrypted,
        [Path("input/alpha.txt")],
        password=b"secret",
        block_size=64 * 1024,
    )
    encrypted_before = encrypted.read_bytes()
    with pytest.raises(RuntimeError):
        pyzarlib.add_archive(encrypted, [added])
    assert encrypted.read_bytes() == encrypted_before


def test_list_and_extract_stop_at_selected_commit(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    original_commit = pyzarlib.info_archive(archive)[0]["id"]
    new_file = tmp_path / "input" / "later.txt"
    new_file.write_text("later", encoding="utf-8")
    pyzarlib.add_archive(archive, [Path("input/later.txt")])

    assert "input/later.txt" not in {
        entry["path"] for entry in pyzarlib.list_archive(archive, to=original_commit)
    }
    plan = pyzarlib.extract_archive(
        archive,
        tmp_path / "to",
        to=original_commit,
        dry_run=True,
    )
    assert "later.txt" not in {Path(item["path"]).name for item in plan["files"]}

    with pytest.raises(RuntimeError, match="not found"):
        pyzarlib.list_archive(archive, to="ffffffff")


def test_join_compacts_selected_range_and_preserves_suffix(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    first = pyzarlib.info_archive(archive)[0]["id"]
    added_one = tmp_path / "input" / "one.txt"
    added_one.write_text("one", encoding="utf-8")
    pyzarlib.add_archive(archive, [Path("input/one.txt")])
    added_two = tmp_path / "input" / "two.txt"
    added_two.write_text("two", encoding="utf-8")
    pyzarlib.add_archive(archive, [Path("input/two.txt")])
    before = pyzarlib.info_archive(archive)
    to_id = before[1]["id"]
    suffix_id = before[2]["id"]

    pyzarlib.join_archive(archive, first, to_id)

    after = pyzarlib.info_archive(archive)
    assert len(after) == 2
    assert after[-1]["id"] == suffix_id
    assert {entry["path"] for entry in pyzarlib.list_archive(archive)} >= {
        "input/one.txt",
        "input/two.txt",
    }
    assert pyzarlib.check_archive(archive)["commits"] == 2


def test_extract_existing_file_policies_and_filters(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    destination = tmp_path / "existing"
    target = destination / "input" / "alpha.txt"
    target.parent.mkdir(parents=True)
    target.write_bytes(b"keep existing")

    with pytest.raises(RuntimeError, match="already exists"):
        pyzarlib.extract_archive(archive, destination)
    assert target.read_bytes() == b"keep existing"

    pyzarlib.extract_archive(archive, destination, existing="skip")
    assert target.read_bytes() == b"keep existing"
    pyzarlib.extract_archive(archive, destination, existing="overwrite")
    assert target.read_bytes() == b"alpha contents"

    filtered = pyzarlib.extract_archive(
        archive,
        tmp_path / "filtered-out",
        dry_run=True,
        include_files=["*.txt"],
    )
    assert {Path(item["path"]).name for item in filtered["files"]} == {
        "alpha.txt",
        "empty.txt",
    }


def test_memory_extraction_returns_full_files_and_slices(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    archive = create_sample_archive(tmp_path, monkeypatch)
    full = pyzarlib.extract_archive_to_memory(archive)
    assert full["input/alpha.txt"] == b"alpha contents"
    assert full["input/nested/beta.bin"] == bytes(range(128))
    assert full["input/empty.txt"] == b""

    sliced = pyzarlib.extract_archive_to_memory(
        archive,
        offset=13,
        size_limit=20,
    )
    assert sliced["input/alpha.txt"] == b"s"
    assert sliced["input/nested/beta.bin"] == bytes(range(13, 33))
    assert sliced["input/empty.txt"] == b""

    beyond_end = pyzarlib.extract_archive_to_memory(
        archive,
        offset=1000,
    )
    assert beyond_end == {
        "input/alpha.txt": b"",
        "input/nested/beta.bin": b"",
        "input/empty.txt": b"",
    }

    filtered = pyzarlib.extract_archive_to_memory(
        archive,
        include_files=["*.txt"],
        exclude_files=["input/empty.txt"],
    )
    assert filtered == {"input/alpha.txt": b"alpha contents"}


def test_encrypted_archive_operations_authenticate_password(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    create_sample_archive(tmp_path, monkeypatch)
    encrypted = tmp_path / "encrypted.zar"
    pyzarlib.create_archive(
        encrypted,
        [Path("input/alpha.txt")],
        password=b"correct password",
        block_size=64 * 1024,
    )

    report = pyzarlib.check_archive(encrypted, password=b"correct password")
    assert report["commits"] == 1
    assert pyzarlib.list_archive(encrypted, password=b"correct password")[0]["path"] == (
        "input/alpha.txt"
    )
    assert pyzarlib.extract_archive_to_memory(
        encrypted,
        password=b"correct password",
    ) == {"input/alpha.txt": b"alpha contents"}

    with pytest.raises(RuntimeError):
        pyzarlib.check_archive(encrypted, password=b"wrong password")
    locked = tmp_path / "locked"
    plan = pyzarlib.extract_archive(encrypted, locked)
    assert plan["files"] == []
    assert pyzarlib.list_archive(encrypted) == []
    assert pyzarlib.extract_archive_to_memory(encrypted) == {}
    assert not (locked / "input" / "alpha.txt").exists()

    (tmp_path / "visible.txt").write_bytes(b"visible")
    pyzarlib.add_archive(
        encrypted,
        [Path("visible.txt")],
        passwords={"00000001": b"correct password"},
        block_size=64 * 1024,
    )
    assert pyzarlib.extract_archive_to_memory(encrypted) == {
        "visible.txt": b"visible"
    }
    partial = tmp_path / "partial"
    plan = pyzarlib.extract_archive(encrypted, partial)
    assert {Path(item["path"]).name for item in plan["files"]} == {"visible.txt"}
    assert (partial / "visible.txt").read_bytes() == b"visible"
    assert not (partial / "input" / "alpha.txt").exists()
    assert pyzarlib.extract_archive_to_memory(
        encrypted, passwords={"00000001": b"correct password"}
    ) == {"input/alpha.txt": b"alpha contents", "visible.txt": b"visible"}


@pytest.mark.parametrize("aead", ["aes-256-gcm", "chacha20-poly1305"])
def test_selected_aead_can_create_check_and_extract(
    tmp_path: Path, aead: str
) -> None:
    source = tmp_path / "source.txt"
    source.write_bytes(b"encrypted example")
    archive = tmp_path / f"{aead}.zar"
    password = b"sample-password"

    result = pyzarlib.create_archive(
        archive,
        [source],
        password=password,
        aead=aead,
        block_size=64 * 1024,
    )
    assert result["aead"] == aead
    assert pyzarlib.check_archive(archive, password=password)["commits"] == 1
    assert pyzarlib.list_archive(archive, password=password)[0]["path"] == "source.txt"
    assert pyzarlib.extract_archive_to_memory(
        archive,
        password=password,
    ) == {"source.txt": b"encrypted example"}

    destination = tmp_path / "restored"
    pyzarlib.extract_archive(
        archive,
        destination,
        password=password,
    )
    assert (destination / "source.txt").read_bytes() == b"encrypted example"

def test_commits_accept_individual_passwords_and_data_only_headers(tmp_path: Path) -> None:
    first = tmp_path / "first.txt"
    second = tmp_path / "second.txt"
    first.write_bytes(b"first")
    second.write_bytes(b"second")
    archive = tmp_path / "mixed.zar"

    pyzarlib.create_archive(
        archive,
        [first],
        password=b"first-password",
        encryption_scope="data",
        block_size=64 * 1024,
    )
    info = pyzarlib.info_archive(archive)
    assert info[0]["id"] == "00000001"
    assert info[0]["header_encrypted"] is False
    assert info[0]["data_encrypted"] is True
    assert info[0]["encryption_algorithm"] == "aes-256-gcm"

    pyzarlib.add_archive(
        archive,
        [second],
        password=b"second-password",
        aead="chacha20-poly1305",
        passwords={"00000001": b"first-password"},
        block_size=64 * 1024,
    )
    commit_passwords = {
        "00000001": b"first-password",
        "00000002": b"second-password",
    }
    assert len(pyzarlib.list_archive(archive, passwords=commit_passwords)) == 2
    assert pyzarlib.extract_archive_to_memory(
        archive, passwords=commit_passwords
    ) == {"first.txt": b"first", "second.txt": b"second"}
    with pytest.raises(RuntimeError):
        pyzarlib.extract_archive_to_memory(archive, password=b"first-password")


def test_encrypt_and_decrypt_selected_commits(tmp_path: Path) -> None:
    source = tmp_path / "source.txt"
    source.write_bytes(b"transform me")
    archive = tmp_path / "source.zar"
    output = tmp_path / "transformed.zar"
    pyzarlib.create_archive(archive, [source], block_size=64 * 1024)
    commit_id = pyzarlib.info_archive(archive)[0]["id"]

    pyzarlib.encrypt_archive_commits(
        archive,
        commit_id,
        commit_id,
        b"old-password",
        encryption_scope="header",
    )
    pyzarlib.encrypt_archive_commits(
        archive,
        commit_id,
        commit_id,
        b"new-password",
        output=output,
        aead="chacha20-poly1305",
        encryption_scope="header-and-data",
        passwords={commit_id: b"old-password"},
        strict=True,
    )
    transformed = pyzarlib.info_archive(output)[0]
    assert transformed["header_encrypted"] is True
    assert transformed["data_encrypted"] is True
    assert pyzarlib.extract_archive_to_memory(
        output,
        password=b"new-password",
    ) == {"source.txt": b"transform me"}
    assert pyzarlib.info_archive(archive)[0]["header_encrypted"] is True

    pyzarlib.decrypt_archive_commits(
        output,
        commit_id,
        commit_id,
        password=b"new-password",
        strict=True,
    )
    decrypted = pyzarlib.info_archive(output)[0]
    assert decrypted["header_encrypted"] is False
    assert decrypted["data_encrypted"] is False
    assert pyzarlib.extract_archive_to_memory(output) == {"source.txt": b"transform me"}


def test_extension_is_safe_for_concurrent_python_threads(tmp_path: Path) -> None:
    payloads = [bytes([index]) * (64 * 1024 + index) for index in range(8)]

    def create_check_and_read(index: int, payload: bytes) -> tuple[int, bytes]:
        source = tmp_path / f"thread-{index}.bin"
        archive = tmp_path / f"thread-{index}.zar"
        source.write_bytes(payload)
        pyzarlib.create_archive(archive, [source], block_size=64 * 1024)
        assert pyzarlib.check_archive(archive)["commits"] == 1
        return index, pyzarlib.extract_archive_to_memory(archive)[source.name]

    with ThreadPoolExecutor(max_workers=8) as executor:
        results = list(executor.map(create_check_and_read, range(8), payloads))

    assert results == list(enumerate(payloads))


def test_free_threaded_interpreter_keeps_gil_disabled() -> None:
    if sysconfig.get_config_var("Py_GIL_DISABLED") != 1:
        pytest.skip("requires a free-threaded CPython build")
    assert not sys._is_gil_enabled()


def test_custom_metadata_reads_sets_replaces_and_removes_values(
    tmp_path: Path,
) -> None:
    source = tmp_path / "input.txt"
    source.write_text("metadata test", encoding="utf-8")
    archive = tmp_path / "metadata.zar"
    pyzarlib.create_archive(archive, [source])

    assert pyzarlib.read_custom_metadata(archive) == {}
    pyzarlib.update_custom_metadata(
        archive,
        set={"author": "Jane", "revision": 3, "ratio": 1.5},
    )
    assert pyzarlib.read_custom_metadata(archive) == {
        "author": "Jane",
        "revision": 3,
        "ratio": 1.5,
    }

    pyzarlib.update_custom_metadata(
        archive,
        set={"revision": 4},
        remove=["author"],
    )
    assert pyzarlib.read_custom_metadata(archive) == {
        "revision": 4,
        "ratio": 1.5,
    }
    assert len(pyzarlib.info_archive(archive)) == 3

    with pytest.raises(ValueError, match="booleans"):
        pyzarlib.update_custom_metadata(archive, set={"enabled": True})
    with pytest.raises(RuntimeError, match="zar."):
        pyzarlib.update_custom_metadata(archive, set={"zar.internal": "no"})
    with pytest.raises(ValueError, match="finite"):
        pyzarlib.update_custom_metadata(archive, set={"invalid": float("inf")})

# `zarc create` and `zarc add` pipelines

These diagrams follow the current CLI and `zarlib::operations` implementations.
Both commands scan source paths into canonical archive-relative paths, apply
filters, and feed selected entries through the shared scan/encode pipeline.
They differ in archive publication and commit chaining. Either operation can
create a password-encrypted commit using AES-256-GCM or ChaCha20-Poly1305 and
the selected header/data encryption scope.

## Create

`create` writes a new one-commit archive to a unique temporary file in the
destination directory. Data block frames are streamed before the logical header
frame. With `--password`, a new DEK and descriptor are created before scanning.
The `--encryption-scope` choice controls whether blocks, the logical header, or
both are encrypted.

```mermaid
%% zarc create — working pipeline
flowchart TD
  n0(["Start"])
  n1["Parse create arguments"]
  n2["Resolve block size and compression level"]
  n3["Build file/folder filters"]
  n4{"Invalid options or filters?"}
  n5["Return error"]
  n6(["End"])
  n7{"Password encryption requested?"}
  n8["Prompt for password and read encryption scope/AEAD"]
  n9["Check destination filename and parent directory"]
  n10{"Destination exists and overwrite is off?"}
  n11["Return #quot;archive already exists#quot;"]
  n12(["End"])
  n13["Create exclusive temporary archive beside destination"]
  n14["Write ZAR0 container header and placeholder first-header offset"]
  n15{"Password supplied?"}
  n16["Generate DEK and password-wrapping descriptor with scope"]
  n17{"Scope encrypts data?"}
  n18["Configure inline block encryption"]
  n19["Keep data blocks unencrypted"]
  n20["Configure unencrypted block encoding"]
  n21["Resolve input paths and archive-relative prefixes"]
  n22["Walk input trees and classify entries"]
  n23{"Scan/path error?"}
  n24["Return error, temporary file removed"]
  n25(["End"])
  n26["Apply include/exclude filters"]
  n27["Report input summary and progress total"]
  n28{"Selected entries remain?"}
  n29{"Entry is a directory?"}
  n30["Validate path and record directory operation"]
  n31{"Metadata enabled?"}
  n32["Capture directory metadata"]
  n33{"Entry is a symlink?"}
  n34["Record symlink target and optional metadata"]
  n35{"Entry is a supported special file?"}
  n36{"Special files enabled?"}
  n37["Record pipe/device operation and optional metadata"]
  n38["Accumulate special-file warning"]
  n39["Skip and accumulate warning"]
  n40{"Entry is unsupported?"}
  n41{"Strict mode?"}
  n42["Return error, temporary file removed"]
  n43(["End"])
  n44["Skip and accumulate warning"]
  n45["Validate canonical path and reject duplicate archive paths"]
  n46{"Empty file?"}
  n47["Record zero-size file with no block references"]
  n48["Read file in reader workers"]
  n49{"Permission denied and strict is off?"}
  n50["Skip file and accumulate warning"]
  n51{"Read error or file changed?"}
  n52["Return error, temporary file removed"]
  n53(["End"])
  n54["Detect hard links and duplicate contents within this create"]
  n55{"Duplicate contents?"}
  n56["Reuse this create's local block references"]
  n57["Split into blocks using configured block size"]
  n58["Compress unless extension is compression-exempt"]
  n59{"Password supplied?"}
  n60["Encrypt each block inline"]
  n61["Write data block frames in local-index order"]
  n62["Record file size, checksum, block references, and optional metadata"]
  n63{"No TOC changes were produced?"}
  n64["Return #quot;no supported files or directories#quot;"]
  n65(["End"])
  n66["Encode logical TOC header and optional entry metadata"]
  n67["Compress header and encrypt it only when scope includes header"]
  n68["Write header frame after data and append its offset"]
  n69["Update container first-header offset"]
  n70["Read back and validate header and expected archive length"]
  n71{"Validation failed?"}
  n72["Return error, temporary file removed"]
  n73(["End"])
  n74{"Overwrite enabled?"}
  n75["Replace destination with completed temporary archive"]
  n76["Hard-link temporary archive to destination without clobbering"]
  n77["Remove temporary file"]
  n78["Return report and warnings to CLI"]
  n79(["End"])
  n0 --> n1
  n1 --> n2
  n2 --> n3
  n3 --> n4
  n4 -->|"yes"| n5
  n5 --> n6
  n4 -->|"no"| n7
  n7 -->|"yes"| n8
  n8 --> n9
  n7 -->|"no"| n9
  n9 --> n10
  n10 -->|"yes"| n11
  n11 --> n12
  n10 -->|"no"| n13
  n13 --> n14
  n14 --> n15
  n15 -->|"yes"| n16
  n16 --> n17
  n17 -->|"yes"| n18
  n17 -->|"no"| n19
  n15 -->|"no"| n20
  n18 --> n21
  n19 --> n21
  n20 --> n21
  n21 --> n22
  n22 --> n23
  n23 -->|"yes"| n24
  n24 --> n25
  n23 -->|"no"| n26
  n26 --> n27
  n27 --> n28
  n28 -->|"yes"| n29
  n29 -->|"yes"| n30
  n30 --> n31
  n31 -->|"yes"| n32
  n29 -->|"no"| n33
  n33 -->|"yes"| n34
  n33 -->|"no"| n35
  n35 -->|"yes"| n36
  n36 -->|"yes"| n37
  n37 --> n38
  n36 -->|"no"| n39
  n35 -->|"no"| n40
  n40 -->|"yes"| n41
  n41 -->|"yes"| n42
  n42 --> n43
  n41 -->|"no"| n44
  n40 -->|"regular file"| n45
  n45 --> n46
  n46 -->|"yes"| n47
  n46 -->|"no"| n48
  n48 --> n49
  n49 -->|"yes"| n50
  n49 -->|"no"| n51
  n51 -->|"yes"| n52
  n52 --> n53
  n51 -->|"read succeeded"| n54
  n54 --> n55
  n55 -->|"yes"| n56
  n55 -->|"no"| n57
  n57 --> n58
  n58 --> n59
  n59 -->|"yes"| n60
  n60 --> n61
  n59 -->|"no"| n61
  n56 --> n62
  n61 --> n62
  n32 --> n28
  n31 -->|"no"| n28
  n34 --> n28
  n38 --> n28
  n39 --> n28
  n44 --> n28
  n47 --> n28
  n50 --> n28
  n62 --> n28
  n28 -->|"no"| n63
  n63 -->|"yes"| n64
  n64 --> n65
  n63 -->|"no"| n66
  n66 --> n67
  n67 --> n68
  n68 --> n69
  n69 --> n70
  n70 --> n71
  n71 -->|"yes"| n72
  n72 --> n73
  n71 -->|"no"| n74
  n74 -->|"yes"| n75
  n74 -->|"no"| n76
  n75 --> n77
  n76 --> n77
  n77 --> n78
  n78 --> n79
```

## Add

`add` appends a commit that may be unencrypted or encrypted independently of
earlier commits. It never writes directly into the existing archive: new data
and the combined archive are staged beside it, validated, and then the staged
archive replaces the original. Existing commits remain in place; the previous
last-commit link is updated to point to the new commit. For encrypted history,
`--password` provides a fallback and `--password-for COMMIT_ID` supplies
per-commit overrides.

```mermaid
%% zarc add — working pipeline
flowchart TD
  n0(["Start"])
  n1["Parse add arguments"]
  n2["Resolve block size and compression level"]
  n3["Build file/folder filters"]
  n4{"Invalid options or filters?"}
  n5["Return error"]
  n6(["End"])
  n7["Check archive path and parent directory"]
  n8["Read commit descriptors and prompt for required passwords"]
  n9["Load effective TOC using per-commit passwords and fallback"]
  n10{"Archive or TOC invalid/unreadable?"}
  n11["Return error without modifying archive"]
  n12(["End"])
  n13["Choose next commit ID"]
  n14["Create exclusive staged-data file beside archive"]
  n15{"New commit encryption requested?"}
  n16["Generate DEK and descriptor from password, AEAD, and scope"]
  n17{"Scope encrypts data?"}
  n18["Configure inline block encryption"]
  n19["Resolve input paths and archive-relative prefixes"]
  n20["Walk input trees and classify entries"]
  n21{"Scan/path error?"}
  n22["Return error, staged files removed"]
  n23(["End"])
  n24["Apply include/exclude filters"]
  n25["Report input summary and progress total"]
  n26{"Selected entries remain?"}
  n27{"Entry is a directory?"}
  n28["Validate path and record directory operation"]
  n29{"Metadata enabled?"}
  n30["Capture directory metadata"]
  n31{"Entry is a symlink?"}
  n32["Record symlink target and optional metadata"]
  n33{"Entry is a supported special file?"}
  n34{"Special files enabled?"}
  n35["Record pipe/device operation and optional metadata"]
  n36["Accumulate special-file warning"]
  n37["Skip and accumulate warning"]
  n38{"Entry is unsupported?"}
  n39{"Strict mode?"}
  n40["Return error, staged files removed"]
  n41(["End"])
  n42["Skip and accumulate warning"]
  n43["Validate canonical path and reject duplicate paths in this add"]
  n44{"Empty file?"}
  n45["Record zero-size file with no block references"]
  n46["Read file in reader workers"]
  n47{"Permission denied and strict is off?"}
  n48["Skip file and accumulate warning"]
  n49{"Read error or file changed?"}
  n50["Return error, staged files removed"]
  n51(["End"])
  n52["Detect hard links and duplicate contents within this add"]
  n53{"Duplicate contents?"}
  n54["Reuse this add's local block references"]
  n55["Split into blocks using configured block size"]
  n56["Compress unless extension is compression-exempt"]
  n57["Encrypt selected block payloads and write frames in local-index order"]
  n58["Record file size, checksum, block references, and optional metadata"]
  n59{"No TOC changes were produced?"}
  n60["Return #quot;no supported files or directories#quot;"]
  n61(["End"])
  n62["Encode logical TOC header and optional entry metadata"]
  n63["Flush staged data"]
  n64["Build header frame, encrypting only when selected scope includes the header"]
  n65["Create staged full archive"]
  n66["Copy original archive unchanged into staged full archive"]
  n67["Append zero next-commit pointer, new data, new header, and trailing header offset"]
  n68{"Existing commits are present?"}
  n69["Patch previous last commit's next-header pointer"]
  n70["Set container first-header offset"]
  n71["Validate new commit body and its local block references against TOC changes"]
  n72["Validate all staged commit bodies with their commit-specific passwords"]
  n73{"Validation failed?"}
  n74["Return error, original archive preserved, staged files removed"]
  n75(["End"])
  n76["Rename staged full archive over original archive"]
  n77["Remove staged data file"]
  n78["Return success and warnings to CLI"]
  n79(["End"])
  n0 --> n1
  n1 --> n2
  n2 --> n3
  n3 --> n4
  n4 -->|"yes"| n5
  n5 --> n6
  n4 -->|"no"| n7
  n7 --> n8
  n8 --> n9
  n9 --> n10
  n10 -->|"yes"| n11
  n11 --> n12
  n10 -->|"no"| n13
  n13 --> n14
  n14 --> n15
  n15 -->|"yes"| n16
  n16 --> n17
  n17 -->|"yes"| n18
  n18 --> n19
  n17 -->|"no"| n19
  n15 -->|"no"| n19
  n19 --> n20
  n20 --> n21
  n21 -->|"yes"| n22
  n22 --> n23
  n21 -->|"no"| n24
  n24 --> n25
  n25 --> n26
  n26 -->|"yes"| n27
  n27 -->|"yes"| n28
  n28 --> n29
  n29 -->|"yes"| n30
  n27 -->|"no"| n31
  n31 -->|"yes"| n32
  n31 -->|"no"| n33
  n33 -->|"yes"| n34
  n34 -->|"yes"| n35
  n35 --> n36
  n34 -->|"no"| n37
  n33 -->|"no"| n38
  n38 -->|"yes"| n39
  n39 -->|"yes"| n40
  n40 --> n41
  n39 -->|"no"| n42
  n38 -->|"regular file"| n43
  n43 --> n44
  n44 -->|"yes"| n45
  n44 -->|"no"| n46
  n46 --> n47
  n47 -->|"yes"| n48
  n47 -->|"no"| n49
  n49 -->|"yes"| n50
  n50 --> n51
  n49 -->|"read succeeded"| n52
  n52 --> n53
  n53 -->|"yes"| n54
  n53 -->|"no"| n55
  n55 --> n56
  n56 --> n57
  n54 --> n58
  n57 --> n58
  n30 --> n26
  n29 -->|"no"| n26
  n32 --> n26
  n36 --> n26
  n37 --> n26
  n42 --> n26
  n45 --> n26
  n48 --> n26
  n58 --> n26
  n26 -->|"no"| n59
  n59 -->|"yes"| n60
  n60 --> n61
  n59 -->|"no"| n62
  n62 --> n63
  n63 --> n64
  n64 --> n65
  n65 --> n66
  n66 --> n67
  n67 --> n68
  n68 -->|"yes"| n69
  n68 -->|"no"| n70
  n69 --> n71
  n70 --> n71
  n71 --> n72
  n72 --> n73
  n73 -->|"yes"| n74
  n74 --> n75
  n73 -->|"no"| n76
  n76 --> n77
  n77 --> n78
  n78 --> n79
```

## Extract

Extraction first loads the effective TOC and validates the data frames needed to
build an extraction plan. The plan retains archive offsets and decoded block
sizes rather than file payloads. Uncompressed sizes are discovered in
$\mathcal{O}(1)$ directly from frame headers (via
`mzstd::decompressor::FrameHeaderInfo`), avoiding redundant full decompression
during planning.

For real extraction, targets are sorted by their initial block's archive offset
to stream data sequentially from storage without random seeks. Workers read each
frame in a single contiguous `read_exact` buffer (`block.encoded_size`) rather
than fragmented micro-reads. Directory components are deduplicated and validated
with cached ancestor symlink checks, pre-creating all unique directories upfront
to avoid per-file directory lock contention. Concurrency is memory-budgeted via
`compression_worker_count(block_size)` and clamped on Windows ($\le 8$ workers)
to prevent NTFS transaction log and filter driver (Windows Defender) lock
serialization. `--dry-run` returns the plan without creating the destination or
writing entries.

```mermaid
%% zarc extract — working pipeline
flowchart TD
  n0(["Start"])
  n1["Parse destination, --to, collision/existing policies, filters, and restore options"]
  n2["Prompt for password if requested"]
  n3["Validate policies, Ask requires interactive progress callback"]
  n4{"Invalid policy, filter, or commit ID?"}
  n5["Return error without writing"]
  n6(["End"])
  n7["Read archive commit chain and logical headers through selected commit"]
  n8["Unlock header-encrypted commits when password is supplied"]
  n9{"Header unavailable, authentication failure, or --to invalid?"}
  n10["Return error without writing"]
  n11(["End"])
  n12["Apply ordered TOC changes and file/folder filters"]
  n13["Summarize selected entries and prepare extraction state"]
  n14{"Selected commit remains?"}
  n15["Read commit header and unlock descriptor when needed"]
  n16{"Encrypted content cannot be unlocked?"}
  n17["Return error without writing"]
  n18(["End"])
  n19["Read block frames and validate boundaries, local indices, scope, and nonces"]
  n20["Retrieve uncompressed size via O(1) frame header content size inspection"]
  n21["Decompress only when encrypted or content size is missing from header"]
  n22{"Frame, checksum, authentication, or decompression error?"}
  n23["Return error without writing"]
  n24(["End"])
  n25["Validate new file references and decoded file sizes"]
  n26["Apply commit TOC changes, removals, and metadata"]
  n27["Retain block offsets, sizes, commit identity, and keys for selected files"]
  n28["Normalize destination path (verbatim prefix on Windows to bypass CWD lock)"]
  n29["Build destination paths from canonical archive paths"]
  n30["Resolve case-folded path collisions with configured policy"]
  n31["Skip or reject symlinks/devices unless restoration is enabled"]
  n32{"Existing policy is Overwrite?"}
  n33["Bypass redundant target exists and metadata checks"]
  n34["Resolve existing destination entries with configured policy"]
  n35{"Path escapes destination, policy rejects, or target is unsafe?"}
  n36["Return error before extraction writes"]
  n37(["End"])
  n38["Build extraction plan"]
  n39{"Dry run?"}
  n40["Return plan, CLI prints planned entries"]
  n41(["End"])
  n42["Deduplicate directory paths and cache ancestor symlink checks"]
  n43["Validate unique destination paths and create destination root"]
  n44["Pre-create all unique directories and file parents upfront"]
  n45{"Special entries are enabled?"}
  n46["Create selected symlinks, pipes, and devices"]
  n47["Apply their available metadata"]
  n48["Sort regular file targets by initial block archive offset for sequential reading"]
  n49["Configure memory-budgeted worker pool (clamped on Windows to avoid NTFS lock thrashing)"]
  n50{"Regular files remain?"}
  n51["Open/create target using existing-file policy (with sequential cache hints)"]
  n52["Stream contiguous block frame bytes in single-pass read_exact"]
  n53["Decode/authenticate blocks in memory and write to target"]
  n54["Check decoded size and optional file checksum"]
  n55{"Write, decode, size, or checksum error?"}
  n56["Return error, already written entries may remain"]
  n57(["End"])
  n58{"Metadata restoration enabled?"}
  n59["Apply compatible file metadata"]
  n60["Close file handle and advance progress"]
  n61["Restore directory metadata in reverse order when requested"]
  n62["Return extraction plan and success"]
  n63(["End"])
  n0 --> n1
  n1 --> n2
  n2 --> n3
  n3 --> n4
  n4 -->|"yes"| n5
  n5 --> n6
  n4 -->|"no"| n7
  n7 --> n8
  n8 --> n9
  n9 -->|"yes"| n10
  n10 --> n11
  n9 -->|"no"| n12
  n12 --> n13
  n13 --> n14
  n14 -->|"yes"| n15
  n15 --> n16
  n16 -->|"yes"| n17
  n17 --> n18
  n16 -->|"no"| n19
  n19 --> n20
  n20 --> n21
  n21 --> n22
  n22 -->|"yes"| n23
  n23 --> n24
  n22 -->|"no"| n25
  n25 --> n26
  n26 --> n27
  n27 --> n14
  n14 -->|"no"| n28
  n28 --> n29
  n29 --> n30
  n30 --> n31
  n31 --> n32
  n32 -->|"yes"| n33
  n32 -->|"no"| n34
  n34 --> n35
  n35 -->|"yes"| n36
  n36 --> n37
  n33 --> n38
  n35 -->|"no"| n38
  n38 --> n39
  n39 -->|"yes"| n40
  n40 --> n41
  n39 -->|"no"| n42
  n42 --> n43
  n43 --> n44
  n44 --> n45
  n45 -->|"yes"| n46
  n46 --> n47
  n47 --> n48
  n45 -->|"no"| n48
  n48 --> n49
  n49 --> n50
  n50 -->|"yes"| n51
  n51 --> n52
  n52 --> n53
  n53 --> n54
  n54 --> n55
  n55 -->|"yes"| n56
  n56 --> n57
  n55 -->|"no"| n58
  n58 -->|"yes"| n59
  n59 --> n60
  n58 -->|"no"| n60
  n60 --> n50
  n50 -->|"no"| n61
  n61 --> n62
  n62 --> n63
```

## Join

`join` compacts an inclusive, contiguous range of commits in physical commit
order. It materializes the selected range's effective state into a replacement
commit, while preserving the prefix and suffix commits. The operation rejects
encrypted archives and stages, validates, then atomically replaces the
original archive.

```mermaid
%% zarc join — working pipeline
flowchart TD
  n0(["Start"])
  n1["Parse archive, --from/--to IDs, and encoding options"]
  n2["Resolve automatic block size if requested"]
  n3["Parse and validate both commit IDs"]
  n4["Check archive parent and reject encrypted commits"]
  n5{"Invalid path, IDs, options, or encrypted archive?"}
  n6["Return error, original unchanged"]
  n7(["End"])
  n8["Walk commit chain in physical order"]
  n9["Validate each commit body and collect offsets, headers, and block indices"]
  n10["Find each requested ID exactly once"]
  n11{"Missing, ambiguous, or reversed range?"}
  n12["Return error, original unchanged"]
  n13(["End"])
  n14["Apply prefix commits to build state before the range"]
  n15["Copy prefix state as the baseline for comparison"]
  n16{"Commit in selected range remains?"}
  n17["Require readable header and unencrypted data"]
  n18{"Encrypted header or data in range?"}
  n19["Reject join, original unchanged"]
  n20(["End"])
  n21["Read and decompress block frames"]
  n22["Apply ordered TOC changes and validate local block references"]
  n23["Materialize changed file contents and verify logical file sizes"]
  n24["Apply removals, directory removals, and special-entry changes"]
  n25{"Suffix has header-encrypted commit?"}
  n26["Reject because final TOC cannot be validated"]
  n27(["End"])
  n28["Diff effective range state against prefix state"]
  n29["Build replacement changes, retaining unchanged prefix entries"]
  n30["Repartition file contents into new blocks and local block indices"]
  n31["Encode replacement logical header and compressed header frame"]
  n32["Create staged archive in original's parent directory"]
  n33["Copy prefix, write replacement commit, and copy suffix"]
  n34["Patch prefix link or container first-header offset"]
  n35{"Suffix exists?"}
  n36["Adjust suffix commit links and trailing header offsets for size delta"]
  n37["Validate every staged commit body and resulting TOC"]
  n38{"Validation failed?"}
  n39["Return error, original preserved, staged file removed"]
  n40(["End"])
  n41["Rename staged archive over original"]
  n42["Return success"]
  n43(["End"])
  n0 --> n1
  n1 --> n2
  n2 --> n3
  n3 --> n4
  n4 --> n5
  n5 -->|"yes"| n6
  n6 --> n7
  n5 -->|"no"| n8
  n8 --> n9
  n9 --> n10
  n10 --> n11
  n11 -->|"yes"| n12
  n12 --> n13
  n11 -->|"no"| n14
  n14 --> n15
  n15 --> n16
  n16 -->|"yes"| n17
  n17 --> n18
  n18 -->|"yes"| n19
  n19 --> n20
  n18 -->|"no"| n21
  n21 --> n22
  n22 --> n23
  n23 --> n24
  n24 --> n16
  n16 -->|"no"| n25
  n25 -->|"yes"| n26
  n26 --> n27
  n25 -->|"no"| n28
  n28 --> n29
  n29 --> n30
  n30 --> n31
  n31 --> n32
  n32 --> n33
  n33 --> n34
  n34 --> n35
  n35 -->|"yes"| n36
  n36 --> n37
  n35 -->|"no"| n37
  n37 --> n38
  n38 -->|"yes"| n39
  n39 --> n40
  n38 -->|"no"| n41
  n41 --> n42
  n42 --> n43
```

## Info

`info` follows commit links and validates each commit header. Standard output
reports per-commit stored and readable logical sizes. Verbose mode additionally
walks block-frame metadata to summarize payload sizes, file groups,
deduplication, and special entries; it does not decompress block payloads.
JSON output contains a compact commit summary, with elapsed time written to
standard error.

```mermaid
%% zarc info — working pipeline
flowchart TD
  n0(["Start"])
  n1["Parse archive path, --verbose, and --json"]
  n2["Open archive and read container header"]
  n3{"Open or container-header error?"}
  n4["Return error"]
  n5(["End"])
  n6["Follow first-header and next-header offsets"]
  n7{"Commit remains?"}
  n8["Read commit header and calculate stored commit size"]
  n9["Validate/decompress logical header when readable"]
  n10{"Header readable?"}
  n11["Sum uncompressed sizes from file put operations"]
  n12["Calculate stored-to-uncompressed ratio"]
  n13["Mark logical size and ratio unavailable"]
  n14{"Verbose?"}
  n15["Collect compressed and uncompressed header statistics"]
  n16{"Logical header readable?"}
  n17["Read block-frame metadata only"]
  n18["Check frame boundaries and duplicate local indices"]
  n19["Summarize file groups, payload sizes, deduplication, and special entries"]
  n20["Mark detailed file statistics unavailable"]
  n21["Append commit summary"]
  n22["Follow next-header offset"]
  n23{"Invalid frame, header, or offset?"}
  n24["Return error"]
  n25(["End"])
  n26{"JSON requested?"}
  n27["Print compact commit JSON to stdout"]
  n28["Print elapsed time to stderr"]
  n29["Print commit lines and requested verbose details to stdout"]
  n30["Print commit count and elapsed time to stdout"]
  n31["Return success"]
  n32(["End"])
  n0 --> n1
  n1 --> n2
  n2 --> n3
  n3 -->|"yes"| n4
  n4 --> n5
  n3 -->|"no"| n6
  n6 --> n7
  n7 -->|"yes"| n8
  n8 --> n9
  n9 --> n10
  n10 -->|"yes"| n11
  n11 --> n12
  n10 -->|"encrypted header"| n13
  n12 --> n14
  n13 --> n14
  n14 -->|"yes"| n15
  n15 --> n16
  n16 -->|"yes"| n17
  n17 --> n18
  n18 --> n19
  n16 -->|"no"| n20
  n19 --> n21
  n20 --> n21
  n14 -->|"no"| n21
  n21 --> n22
  n22 --> n7
  n7 -->|"no"| n23
  n23 -->|"yes"| n24
  n24 --> n25
  n23 -->|"no"| n26
  n26 -->|"yes"| n27
  n27 --> n28
  n26 -->|"no"| n29
  n29 --> n30
  n28 --> n31
  n30 --> n31
  n31 --> n32
```

## Behavior and implementation notes

- CLI argument handling is in [`zarlib-cli/src/main.rs`](../zarlib-cli/src/main.rs);
  archive creation and append logic are in
  [`zarlib/src/operations/create.rs`](../zarlib/src/operations/create.rs) and
  [`zarlib/src/operations/add.rs`](../zarlib/src/operations/add.rs). The
  extract, join, and info implementations are in
  [`zarlib/src/operations/extract.rs`](../zarlib/src/operations/extract.rs),
  [`zarlib/src/operations/join.rs`](../zarlib/src/operations/join.rs), and
  [`zarlib/src/operations/info.rs`](../zarlib/src/operations/info.rs).
- Both operations use the shared scan and block pipeline in
  [`zarlib/src/operations/pipeline.rs`](../zarlib/src/operations/pipeline.rs):
  bounded reader/compression-worker channels keep memory use controlled, and
  the writer emits completed block frames by local block index.
- For create/add, permission-denied files are skipped with a warning only when
  strict mode is disabled. Other read errors and files that change while being
  archived fail the operation. A strict permission error fails the operation.
- Include/exclude filtering is applied to discovered archive-relative paths.
  Excludes take precedence; required parent directories of selected entries
  are retained. The filter implementation is in
  [`zarlib/src/operations/filters.rs`](../zarlib/src/operations/filters.rs).
- Create block indexes start at zero in its new commit. Add also uses indexes
  local to the new commit; the prior commits' indexes are unchanged. Identical
  file contents are deduplicated within the operation, not against older
  commits.
- Create publishes by replacement when overwrite is requested; otherwise a
  hard link publishes the completed file without overwriting a destination
  created concurrently. Add stages in the archive's parent and renames the
  fully checked archive over the original. Temporary files are cleaned up on
  failure, leaving the original add target unchanged.
- Password encryption is supported by create for both block data and the
  logical header. Add rejects archives containing encrypted commits and
  appends only an unencrypted commit.
- The extraction pipeline uses $\mathcal{O}(1)$ frame header content size
  inspection to avoid double-pass decompression during planning, streams
  contiguous block frames via single-pass `read_exact` without micro-reads,
  sorts extraction targets by block archive offset for monotonic sequential
  reading, pre-creates deduplicated directory trees upfront, and bounds worker
  concurrency to prevent NTFS volume journal and filter driver (Windows
  Defender) lock serialization.

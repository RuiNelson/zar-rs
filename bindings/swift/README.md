# CoreZAR

`CoreZAR` is the Swift package for the Rust `zarlib` archive library. It wraps
the C ABI of [`czarlib`](../czarlib/README.md) in Swift types: archive
operations are methods on `ZARArchive`, options and results are structs and
enums, commit IDs are `CommitID` values, errors are thrown as `ZARError`, and
streaming uses Swift reader/writer protocols. See [Documentation](#documentation)
for the DocC reference.

The manifest is [`Package.swift`](../../Package.swift) in the repository root; all
Swift sources, tests, and build scripts are in this directory.

No binaries are distributed. The native library is always compiled from the
Rust sources in this repository on the machine that builds the Swift package.

## Requirements

- Swift 6.0 or later (the package uses the Swift 6 language mode).
- A Rust toolchain supporting the 2024 edition, installed with `rustup`.
- A C compiler for the Rust build (zstd and mimalloc contain C code).

| Platform | Architectures | Native build | Notes |
| --- | --- | --- | --- |
| macOS 11+ | arm64, x86_64 | `BuildCZarLib.sh` (`--universal` for both) or `BuildXCFramework.sh` | |
| Linux (glibc) | x86_64, arm64 | `BuildCZarLib.sh` | Verified with Swift 6.2 on Ubuntu |
| Linux (musl, static executables) | x86_64, arm64 | `BuildCZarLib.sh --target …-unknown-linux-musl` | Needs the Swift Static Linux SDK and `musl-tools`; select the library with `COREZAR_LIB_DIR` |
| Windows 10+ | x86_64, arm64 | `BuildCZarLib.ps1` | MSVC targets only |
| Android | arm64, x86_64 | `BuildCZarLib.sh --target …-linux-android` | Needs Swift 6.3+, the Swift SDK for Android and NDK r27+; armv7 is not available yet |
| WASI | wasm32 | `BuildCZarLib.sh --target wasm32-wasip1` | Needs a WASI C compiler and a Swift SDK for WebAssembly |
| iOS / iPadOS 14+ | arm64 (device), arm64 + x86_64 (simulator) | `BuildXCFramework.sh` | |
| Mac Catalyst 14+ | arm64, x86_64 | `BuildXCFramework.sh --platforms …,maccatalyst` | |
| tvOS 14+ | arm64 (device and simulator), x86_64 simulator | `BuildXCFramework.sh --platforms …,tvos,tvos-simulator` | x86_64 simulator needs `--tier3` |
| watchOS 7+ | arm64 (device and simulator), x86_64 simulator | `BuildXCFramework.sh --platforms …,watchos,watchos-simulator` | x86_64 simulator needs `--tier3`; arm64_32 is not available yet (see below) |
| visionOS 1+ | arm64 (device and simulator) | `BuildXCFramework.sh --platforms …,visionos,visionos-simulator` | Rust has no x86_64 visionOS simulator target |

## Build

From the repository root, build the native library for the host and then the
package:

```sh
bindings/swift/Scripts/BuildCZarLib.sh
swift build
swift test
```

`BuildCZarLib.sh` runs `cargo rustc -p czarlib --crate-type staticlib` and
copies the static library to `target/swift/<platform>/` together with
`native-static-libs.txt`, the system libraries reported by `rustc`.
`Package.swift` links from that directory, so applications are self-contained:
there is no `czarlib` shared library to deploy.

Useful options:

```sh
bindings/swift/Scripts/BuildCZarLib.sh --universal                    # macOS arm64 + x86_64
bindings/swift/Scripts/BuildCZarLib.sh --debug                        # faster Rust build
bindings/swift/Scripts/BuildCZarLib.sh --target aarch64-unknown-linux-gnu --output target/swift/linux-arm64
bindings/swift/Scripts/BuildCZarLib.sh -- --no-default-features       # without mimalloc
```

On Windows, use PowerShell (or run the shell script from Git Bash):

```powershell
pwsh bindings\swift\Scripts\BuildCZarLib.ps1
swift build
```

### Apple devices and simulators

For iOS, tvOS, watchOS, visionOS, and Mac Catalyst, build an XCFramework. It
contains a static library per platform with both architectures merged:

```sh
bindings/swift/Scripts/BuildXCFramework.sh                     # macOS, iOS, iOS Simulator
bindings/swift/Scripts/BuildXCFramework.sh --platforms all     # every Apple platform
```

The result is `bindings/swift/XCFrameworks/CZarLib.xcframework` (the folder's `.gitignore`
keeps it out of Git). When it exists,
`Package.swift` links it on every Apple platform (including macOS), so the
package can be added to an Xcode project or built with `xcodebuild`:

```sh
xcodebuild build -scheme CoreZAR -destination 'generic/platform=iOS'
```

The script reports missing Rust targets with the `rustup target add` command
that installs them.

The x86_64 tvOS and watchOS simulators use Rust targets without a prebuilt
standard library (tier 3). Without them, apps build for devices and for
simulators on Apple silicon, but Xcode's generic "all architectures" simulator
builds fail to link. Add them with `--tier3`, which uses nightly Rust and
`-Zbuild-std`:

```sh
rustup toolchain install nightly --component rust-src
bindings/swift/Scripts/BuildXCFramework.sh --platforms all --tier3
```

Rust has no x86_64 visionOS simulator target, so visionOS simulator builds
must use `ARCHS=arm64` (the default on Apple silicon).

`arm64_32` (Apple Watch Series 4-8) is tier 3 as well. `--arm64_32` tries to
build it, but it currently fails in the `constant_time_eq` 0.4.2 dependency
(pulled in by `rars` through `blake2s_simd`), whose NEON code assumes 64-bit
pointers. Until that is fixed upstream, watchOS archives must be limited to
`ARCHS=arm64` (Apple Watch Series 9, Ultra 2 and later).

Xcode and SwiftPM cache the evaluated manifest: after
creating or deleting the XCFramework, use **File > Packages > Reset Package
Caches** in Xcode or `swift package reset` on the command line.

### Linux musl (fully static executables)

The [Swift Static Linux SDK](https://www.swift.org/documentation/articles/static-linux-getting-started.html)
builds statically linked Linux executables against musl. Build `czarlib` for
the matching Rust musl target and select it with `COREZAR_LIB_DIR`: SwiftPM
reports both glibc and musl as Linux, so the manifest cannot choose the library
on its own. The script writes musl builds to `target/swift/<triple>/` and
prints the build command:

```sh
sudo apt-get install musl-tools                     # musl-gcc for zstd's C code
rustup target add x86_64-unknown-linux-musl
swift sdk install <Static Linux SDK URL> --checksum <checksum>
bindings/swift/Scripts/BuildCZarLib.sh --target x86_64-unknown-linux-musl
COREZAR_LIB_DIR=$PWD/target/swift/x86_64-unknown-linux-musl \
    swift build --swift-sdk x86_64-swift-linux-musl
```

Use `aarch64-unknown-linux-musl` and `aarch64-swift-linux-musl` for arm64.
`musl-gcc` from `musl-tools` targets the host architecture; to build the other
architecture, set `CC_<triple>` to a musl cross compiler (for example
`CC_aarch64_unknown_linux_musl=aarch64-linux-musl-gcc`).

For musl the script disables `czarlib`'s `mimalloc` feature, because the Static
Linux SDK already links mimalloc as the process allocator and a second copy
would clash. The SDK does not include XCTest, so `swift test` cannot run
against it; the package's tests run on glibc Linux instead.

### Cross-compiling and other library locations

The manifest reads three environment variables:

| Variable | Effect |
| --- | --- |
| `COREZAR_LIB_DIR` | Link the static library in this directory instead of `target/swift/<platform>/`. Use it when cross-compiling with `swift build --swift-sdk …`, including Linux musl. |
| `COREZAR_USE_SYSTEM_LIB=1` | Add no search paths: `czarlib` must be on the linker's default search path (for example `/usr/local/lib`). The manifest then uses no unsafe flags, so the package can be consumed as a versioned dependency. |
| `COREZAR_NO_XCFRAMEWORK=1` | Ignore `bindings/swift/XCFrameworks/CZarLib.xcframework`. |

Without `COREZAR_USE_SYSTEM_LIB`, the manifest passes `-L` linker flags, which
SwiftPM only accepts for root packages and for dependencies referenced by path,
branch, or revision.

The system libraries to link come from the `native-static-libs.txt` file the
scripts write next to the library (the list `rustc` reports for that target).
Built-in per-platform defaults are used only when that file is missing.

Android needs Swift 6.3 or later, the matching Swift SDK for Android, and
Android NDK r27 or later. Link the SDK to the NDK once with the script shipped
in the SDK, point Cargo at the NDK's clang for zstd's C code, and give each
architecture its own library directory:

```sh
swift sdk install <Swift SDK for Android URL> --checksum <checksum>
export ANDROID_NDK_HOME=/path/to/android-ndk-r28c
bash ~/.swiftpm/swift-sdks/<android bundle>/swift-android/scripts/setup-android-sdk.sh

ndk_bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin   # darwin-x86_64 on macOS
export CC_aarch64_linux_android=$ndk_bin/aarch64-linux-android28-clang
export AR_aarch64_linux_android=$ndk_bin/llvm-ar
bindings/swift/Scripts/BuildCZarLib.sh --target aarch64-linux-android --output "$PWD/target/swift/aarch64-linux-android"
COREZAR_LIB_DIR=$PWD/target/swift/aarch64-linux-android \
    swift build --swift-sdk aarch64-unknown-linux-android28
```

Use `x86_64-linux-android` and `x86_64-unknown-linux-android28` for the
emulator. armv7 does not build yet: the `pwd` crate, pulled in by `scandir`
through `expanduser`, does not compile for `armv7-linux-androideabi`.

WASI example with the Swift SDK for WebAssembly. zstd is C code, so point the
Rust build at the WASI sysroot shipped in the Swift SDK (`swift sdk configure
--show-configuration` or `~/.swiftpm/swift-sdks` shows its location). The script
disables the `mimalloc` feature for `wasm32` targets automatically:

```sh
export CC_wasm32_wasip1=clang AR_wasm32_wasip1=llvm-ar
export CFLAGS_wasm32_wasip1="--target=wasm32-wasip1 --sysroot=/path/to/wasm32-unknown-wasip1/WASI.sdk"
bindings/swift/Scripts/BuildCZarLib.sh --target wasm32-wasip1
swift build --swift-sdk swift-6.2.4-RELEASE_wasm
```

The Rust standard library for `wasm32-wasip1` needs a few pthread functions that
the Swift SDK's non-threaded wasi-libc lacks; the `CZarLibWASISupport` target
supplies weak single-threaded fallbacks on WASI only. WASI programs can only
access directories preopened by the runtime, and zarlib runs without threads.
Archive updates replace the archive with a rename over the existing file;
runtimes without that operation (such as `wasmkit` in Swift 6.2) report
"Not supported" for create, add and the other writing operations, while
reading, extraction, grep and streaming work.

## Using the package

Add this repository to your app's repository as a Git submodule, for example
in `Vendored/zar-rs`:

```sh
GIT_LFS_SKIP_SMUDGE=1 git submodule add https://github.com/brmmm3/zar-rs.git Vendored/zar-rs
```

`GIT_LFS_SKIP_SMUDGE=1` skips the Git LFS test data (about 400 MB), which the
Swift package does not need. Whoever clones the app later runs
`git clone --recurse-submodules` (or `git submodule update --init`).

Build the native library inside the submodule. The results stay in the
submodule (`target/swift/` and `bindings/swift/XCFrameworks/`), which Git ignores:

```sh
Vendored/zar-rs/bindings/swift/Scripts/BuildCZarLib.sh        # this machine: macOS, Linux, …
Vendored/zar-rs/bindings/swift/Scripts/BuildXCFramework.sh    # iOS and the other Apple platforms
```

Then depend on it by path in the app's `Package.swift`. The package identity is
the folder name, `zar-rs`, and the app's deployment targets must be at least
those of CoreZAR (macOS 11, iOS 14, tvOS 14, watchOS 7, visionOS 1):

```swift
// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "MyApp",
    platforms: [.macOS(.v11), .iOS(.v14)],
    dependencies: [
        .package(path: "Vendored/zar-rs"),
    ],
    targets: [
        .executableTarget(
            name: "MyApp",
            dependencies: [.product(name: "CoreZAR", package: "zar-rs")]
        ),
    ]
)
```

In an Xcode app project, use **File > Add Package Dependencies… > Add Local…**
and select `Vendored/zar-rs` instead.

To update, move the submodule to a newer commit and rebuild the native
library:

```sh
git submodule update --remote Vendored/zar-rs
Vendored/zar-rs/bindings/swift/Scripts/BuildCZarLib.sh
```

## Documentation

The API is documented with [DocC](https://www.swift.org/documentation/docc/).
The catalog in [`Sources/CoreZAR/CoreZAR.docc`](./Sources/CoreZAR/CoreZAR.docc)
has two parts:

- **A landing page** that groups the API by task: history, options, results,
  encryption, streaming, and errors.
- **Reference documentation** for every public type and method, with the
  details that matter in practice: commit name rules, what an operation does
  when it fails, which options need which passwords, and what the streaming
  API requires of your streams.

To read it in Xcode, open the package (`xed .` in the repository root) and
choose **Product > Build Documentation** (⌃⇧⌘D). The package needs its native
library first, so build it as described above.

To build it on the command line, which also reports broken links as warnings:

```sh
xcodebuild docbuild -scheme CoreZAR -destination 'generic/platform=macOS' \
    -derivedDataPath .build/docbuild
open .build/docbuild/Build/Products/Debug/CoreZAR.doccarchive
```

To publish the documentation as a static website, transform the archive:

```sh
xcrun docc process-archive transform-for-static-hosting \
    .build/docbuild/Build/Products/Debug/CoreZAR.doccarchive \
    --output-path docs-site --hosting-base-path zar-rs
```

### A first look

```swift
import CoreZAR

let archive = ZARArchive(path: "backup.zar")
try archive.create(from: ["Documents"], options: CreateOptions(commitName: "baseline"))
try archive.add(["Documents"], options: AddOptions(commitName: "docs_update"))

for commit in try archive.info() {
    print(commit.id, commit.name ?? "-", commit.size)
}

let diff = try archive.diff(from: 1, to: 2)          // what the second commit changed
let old = try archive.data(of: "Documents/hello.txt", at: 1)
try archive.extract(to: "restored", options: ExtractOptions(selection: .upTo(1)))
```

Source paths may also be `.zip`, `.7z`, `.rar`, `.iso`, `.tar`, `.tar.gz`,
`.tgz`, or `.gz` files; the [C guide](../czarlib/README.md) documents the limits
of these imports. For the raw JSON dispatcher behind the typed API, see
`ZARLibrary.executeJSON(_:request:)`.

## Tests

`swift test` runs [`Tests/CoreZARTests`](./Tests/CoreZARTests/CoreZARTests.swift)
against the native library: creation, add/remove/join/undo, listing, info,
check, diff, commit selection and details, filesystem and in-memory extraction,
grep, custom metadata, AES-GCM and ChaCha20-Poly1305 encryption with per-commit
passwords, cross-commit references, streaming with memory and file streams,
callback error propagation, and the JSON encoder and parser. They pass on
macOS, glibc Linux (x86_64 and arm64), and the iOS Simulator.

## Layout

| Path | Contents |
| --- | --- |
| `Sources/CZarLib` | Clang module map over `bindings/czarlib/include/czarlib.h` |
| `Sources/CZarLibWASISupport` | WASI-only pthread fallbacks needed by the Rust standard library |
| `Sources/CoreZAR` | Swift API |
| `Tests/CoreZARTests` | XCTest suite |
| `Scripts/` | Native build scripts |
| `XCFrameworks/` | Output of `BuildXCFramework.sh` (ignored by Git) |

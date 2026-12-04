#!/usr/bin/env bash
# Builds the czarlib static library from source for the CoreZAR Swift package.
#
# The library and the list of system libraries it needs are written to
# target/swift/<platform>/ (macos, linux, android, windows or wasi), where
# Package.swift finds them. Linux musl builds (for the Swift Static Linux SDK)
# go to target/swift/<triple>/ and are selected with COREZAR_LIB_DIR. Use
# BuildXCFramework.sh for iOS, tvOS, watchOS, visionOS and Mac Catalyst.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: bindings/swift/Scripts/BuildCZarLib.sh [options] [-- extra cargo arguments]

Options:
  --target TRIPLE     Rust target triple (default: the host triple).
                      Examples: x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu,
                      x86_64-unknown-linux-musl, aarch64-unknown-linux-musl,
                      aarch64-linux-android, x86_64-pc-windows-msvc, wasm32-wasip1.
  --universal         macOS only: build arm64 and x86_64 and merge them with lipo.
  --debug             Build the debug profile instead of release.
  --output DIR        Output directory (default: target/swift/<platform>, or
                      target/swift/<triple> for musl). Point COREZAR_LIB_DIR
                      at a non-default directory.
  --toolchain NAME    Use a rustup toolchain, e.g. nightly (runs cargo +NAME).
  -h, --help          Show this help.

Extra cargo arguments are passed through, e.g. -- --no-default-features
(disables mimalloc) or -- -Zbuild-std (with --toolchain nightly).
EOF
}

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target=""
profile="release"
output=""
universal=0
toolchain=""
extra=()

while (($#)); do
    case "$1" in
        --target) target="${2:?--target needs a value}"; shift 2 ;;
        --target=*) target="${1#*=}"; shift ;;
        --universal) universal=1; shift ;;
        --debug) profile="debug"; shift ;;
        --output) output="${2:?--output needs a value}"; shift 2 ;;
        --output=*) output="${1#*=}"; shift ;;
        --toolchain) toolchain="${2:?--toolchain needs a value}"; shift 2 ;;
        --toolchain=*) toolchain="${1#*=}"; shift ;;
        -h | --help) usage; exit 0 ;;
        --) shift; extra=("$@"); break ;;
        *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

cargo_cmd=(cargo)
rustc_cmd=(rustc)
if [[ -n "$toolchain" ]]; then
    cargo_cmd+=("+$toolchain")
    rustc_cmd+=("+$toolchain")
fi

host="$("${rustc_cmd[@]}" -vV | sed -n 's/^host: //p')"
target="${target:-$host}"

platform_of() {
    case "$1" in
        *-apple-darwin) echo macos ;;
        *-apple-*)
            echo "error: $1 is an Apple mobile target; use bindings/swift/Scripts/BuildXCFramework.sh" >&2
            return 1 ;;
        *-linux-android* | *-linux-androideabi*) echo android ;;
        *-linux-musl*) echo linux-musl ;;
        *-linux-*) echo linux ;;
        *-windows-msvc) echo windows ;;
        *-windows-gnu*)
            echo "error: Swift on Windows uses the MSVC ABI; use an *-pc-windows-msvc target" >&2
            return 1 ;;
        wasm32-wasi*) echo wasi ;;
        *) echo "error: unsupported target '$1'" >&2; return 1 ;;
    esac
}

platform="$(platform_of "$target")"
# SwiftPM cannot tell glibc from musl (both are .linux), so musl libraries get a
# per-triple directory that is selected explicitly with COREZAR_LIB_DIR.
if [[ "$platform" == linux-musl ]]; then
    default_output="$ROOT/target/swift/$target"
else
    default_output="$ROOT/target/swift/$platform"
fi
output="${output:-$default_output}"
target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"

# Match the deployment targets declared in Package.swift to avoid linker warnings.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

library_name() {
    case "$1" in
        *-windows-msvc) echo czarlib.lib ;;
        *) echo libczarlib.a ;;
    esac
}

# build TRIPLE LOGFILE: builds the static library and records rustc's
# native-static-libs note in LOGFILE.
build() {
    local triple="$1" log="$2"
    local args=(rustc --locked -p czarlib --crate-type staticlib --target "$triple")
    [[ "$profile" == "release" ]] && args+=(--release)
    # The mimalloc feature is unavailable on WASI (as in wasizarlib), and the
    # Swift Static Linux SDK (musl) already links mimalloc as the system
    # allocator, so a second copy would cause duplicate symbols.
    case "$triple" in
        wasm32-* | *-linux-musl*) args+=(--no-default-features) ;;
    esac
    echo "==> Building czarlib ($profile) for $triple" >&2
    "${cargo_cmd[@]}" "${args[@]}" ${extra[@]+"${extra[@]}"} -- --print native-static-libs 2>&1 | tee "$log" >&2
}

# Extracts the library list from rustc's note. Colour codes are removed first:
# with CARGO_TERM_COLOR=always (set by some CI setups) the note ends in an ANSI
# reset sequence that would otherwise stick to the last library name.
native_libs() {
    local esc=$'\033'
    sed -e "s/${esc}\[[0-9;]*[A-Za-z]//g" "$1" | sed -n 's/.*native-static-libs: //p' | tail -n 1
}

mkdir -p "$output"
log_dir="$(mktemp -d)"
trap 'rm -rf "$log_dir"' EXIT

if ((universal)); then
    [[ "$platform" == macos ]] || { echo "error: --universal is only supported for macOS" >&2; exit 2; }
    slices=()
    for triple in aarch64-apple-darwin x86_64-apple-darwin; do
        build "$triple" "$log_dir/$triple.log"
        slices+=("$target_dir/$triple/$profile/libczarlib.a")
    done
    lipo -create "${slices[@]}" -output "$output/libczarlib.a"
    libs="$(native_libs "$log_dir/aarch64-apple-darwin.log")"
else
    build "$target" "$log_dir/build.log"
    name="$(library_name "$target")"
    cp "$target_dir/$target/$profile/$name" "$output/$name"
    libs="$(native_libs "$log_dir/build.log")"
fi

if [[ -n "$libs" ]]; then
    printf '%s\n' "$libs" > "$output/native-static-libs.txt"
elif [[ ! -f "$output/native-static-libs.txt" ]]; then
    echo "warning: rustc did not report native-static-libs; using the defaults in Package.swift" >&2
fi

echo "==> czarlib for $target is in $output" >&2
if [[ "$platform" == linux-musl ]]; then
    echo "    Build with: COREZAR_LIB_DIR=$output swift build --swift-sdk ${target%%-*}-swift-linux-musl" >&2
elif [[ "$output" != "$default_output" ]]; then
    echo "    Set COREZAR_LIB_DIR=$output when building the Swift package." >&2
fi

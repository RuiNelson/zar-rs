#!/usr/bin/env bash
# Builds bindings/swift/XCFrameworks/CZarLib.xcframework from source for the CoreZAR Swift
# package. When it exists, Package.swift links it on Apple platforms, which is
# what iOS, tvOS, watchOS, visionOS and Mac Catalyst builds (Xcode or
# xcodebuild) need. Requires macOS with Xcode and rustup.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: bindings/swift/Scripts/BuildXCFramework.sh [options] [-- extra cargo arguments]

Options:
  --platforms LIST   Comma-separated slices (default: macos,ios,ios-simulator).
                     Available: macos, ios, ios-simulator, maccatalyst, tvos,
                     tvos-simulator, watchos, watchos-simulator, visionos,
                     visionos-simulator, or "all".
  --tier3            Also build the x86_64 tvOS and watchOS simulator slices
                     that Xcode includes in generic (all-architecture) builds.
                     These Rust targets are tier 3: they are built with the
                     nightly toolchain (override with --tier3-toolchain) and
                     -Zbuild-std, which need:
                       rustup toolchain install nightly --component rust-src
                     Rust has no x86_64 visionOS simulator target.
  --arm64_32         Also build arm64_32-apple-watchos (Apple Watch Series 4-8),
                     a tier-3 target built like --tier3. Currently fails in the
                     constant_time_eq 0.4.2 dependency (via rars/blake2s_simd).
  --tier3-toolchain NAME
                     Toolchain for tier-3 slices (default: nightly).
  --debug            Build the debug profile instead of release.
  --toolchain NAME   Use a rustup toolchain, e.g. nightly (runs cargo +NAME).
  -h, --help         Show this help.

Missing Rust targets are reported with the rustup command that installs them.
After rebuilding, Xcode may need File > Packages > Reset Package Caches.
EOF
}

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
platforms="macos,ios,ios-simulator"
profile="release"
toolchain=""
tier3=0
arm64_32=0
tier3_toolchain="nightly"
extra=()

while (($#)); do
    case "$1" in
        --platforms) platforms="${2:?--platforms needs a value}"; shift 2 ;;
        --platforms=*) platforms="${1#*=}"; shift ;;
        --tier3) tier3=1; shift ;;
        --arm64_32) arm64_32=1; shift ;;
        --tier3-toolchain) tier3_toolchain="${2:?--tier3-toolchain needs a value}"; shift 2 ;;
        --tier3-toolchain=*) tier3_toolchain="${1#*=}"; shift ;;
        --debug) profile="debug"; shift ;;
        --toolchain) toolchain="${2:?--toolchain needs a value}"; shift 2 ;;
        --toolchain=*) toolchain="${1#*=}"; shift ;;
        -h | --help) usage; exit 0 ;;
        --) shift; extra=("$@"); break ;;
        *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

if [[ "$platforms" == all ]]; then
    platforms="macos,ios,ios-simulator,maccatalyst,tvos,tvos-simulator,watchos,watchos-simulator,visionos,visionos-simulator"
fi

cargo_cmd=(cargo)
rustup_cmd=(rustup)
if [[ -n "$toolchain" ]]; then
    cargo_cmd+=("+$toolchain")
    rustup_cmd+=("+$toolchain")
fi

# Deployment targets declared in Package.swift.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-14.0}"
export TVOS_DEPLOYMENT_TARGET="${TVOS_DEPLOYMENT_TARGET:-14.0}"
export WATCHOS_DEPLOYMENT_TARGET="${WATCHOS_DEPLOYMENT_TARGET:-7.0}"
export XROS_DEPLOYMENT_TARGET="${XROS_DEPLOYMENT_TARGET:-1.0}"

triples_for() {
    case "$1" in
        macos) echo "aarch64-apple-darwin x86_64-apple-darwin" ;;
        ios) echo "aarch64-apple-ios" ;;
        ios-simulator) echo "aarch64-apple-ios-sim x86_64-apple-ios" ;;
        maccatalyst) echo "aarch64-apple-ios-macabi x86_64-apple-ios-macabi" ;;
        tvos) echo "aarch64-apple-tvos" ;;
        tvos-simulator) echo "aarch64-apple-tvos-sim" ;;
        watchos) echo "aarch64-apple-watchos" ;;
        watchos-simulator) echo "aarch64-apple-watchos-sim" ;;
        visionos) echo "aarch64-apple-visionos" ;;
        visionos-simulator) echo "aarch64-apple-visionos-sim" ;;
        *) echo "error: unknown platform '$1'" >&2; return 1 ;;
    esac
}

# Tier-3 slices: no prebuilt std, built with -Zbuild-std.
tier3_triples_for() {
    case "$1" in
        tvos-simulator) ((tier3)) && echo "x86_64-apple-tvos" ;;
        watchos) ((arm64_32)) && echo "arm64_32-apple-watchos" ;;
        watchos-simulator) ((tier3)) && echo "x86_64-apple-watchos-sim" ;;
    esac
    return 0
}

IFS=',' read -r -a slices <<< "$platforms"

# Check that every needed Rust target is available before building anything.
installed="$("${rustup_cmd[@]}" target list --installed 2>/dev/null || true)"
missing=()
for slice in "${slices[@]}"; do
    for triple in $(triples_for "$slice"); do
        grep -qx "$triple" <<< "$installed" || missing+=("$triple")
    done
done
if ((${#missing[@]})); then
    echo "error: missing Rust targets. Install them with:" >&2
    echo "  rustup ${toolchain:++$toolchain }target add ${missing[*]}" >&2
    exit 1
fi
if ((tier3 || arm64_32)) && ! rustup "+$tier3_toolchain" component list --installed 2>/dev/null | grep -q '^rust-src'; then
    echo "error: tier-3 slices need: rustup toolchain install $tier3_toolchain --component rust-src" >&2
    exit 1
fi

target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
work="$ROOT/target/swift/xcframework-build"
output="$ROOT/bindings/swift/XCFrameworks/CZarLib.xcframework"
rm -rf "$work"
mkdir -p "$work/Headers/CZarLib"

cp "$ROOT/bindings/czarlib/include/czarlib.h" "$ROOT/bindings/swift/Sources/CZarLib/corezar_support.h" "$work/Headers/CZarLib/"
cat > "$work/Headers/CZarLib/module.modulemap" <<'EOF'
module CZarLib {
    header "czarlib.h"
    header "corezar_support.h"
    export *
}
EOF

arguments=()
for slice in "${slices[@]}"; do
    libraries=()
    for triple in $(triples_for "$slice") $(tier3_triples_for "$slice"); do
        args=(rustc --locked -p czarlib --crate-type staticlib --target "$triple")
        [[ "$profile" == release ]] && args+=(--release)
        command=("${cargo_cmd[@]}")
        if [[ " $(tier3_triples_for "$slice") " == *" $triple "* ]]; then
            command=(cargo "+$tier3_toolchain")
            args+=(-Zbuild-std=std,panic_abort)
        fi
        echo "==> Building czarlib ($profile) for $triple" >&2
        "${command[@]}" "${args[@]}" ${extra[@]+"${extra[@]}"}
        libraries+=("$target_dir/$triple/$profile/libczarlib.a")
    done
    mkdir -p "$work/$slice"
    lipo -create "${libraries[@]}" -output "$work/$slice/libczarlib.a"
    arguments+=(-library "$work/$slice/libczarlib.a" -headers "$work/Headers")
done

rm -rf "$output"
mkdir -p "$(dirname "$output")"
xcodebuild -create-xcframework "${arguments[@]}" -output "$output" >&2
rm -rf "$work"
echo "==> $output" >&2

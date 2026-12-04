// swift-tools-version:6.0
//
// CoreZAR: Swift bindings for the ZAR archive library.
//
// The Swift sources live in `bindings/swift/`. CoreZAR wraps the C ABI of the `czarlib`
// Rust crate, which is always built from source on the developer's machine;
// this package ships no prebuilt binaries. Build the native library first:
//
//   bindings/swift/Scripts/BuildCZarLib.sh            # macOS, Linux, Android, WASI, Windows (Git Bash)
//   bindings/swift/Scripts/BuildCZarLib.ps1           # Windows (PowerShell)
//   bindings/swift/Scripts/BuildXCFramework.sh        # iOS, tvOS, watchOS, visionOS, Mac Catalyst, macOS
//
// The scripts put a static library in `target/swift/<platform>/` (or an
// XCFramework in `bindings/swift/XCFrameworks/CZarLib.xcframework`), which this manifest
// links. Environment variables read here:
//
//   COREZAR_LIB_DIR         Directory containing the static czarlib library to link
//                           (for example when cross-compiling for another architecture,
//                           or for Linux musl with the Static Linux SDK).
//   COREZAR_USE_SYSTEM_LIB  When set to 1, add no search paths and no unsafe flags; czarlib
//                           must then be on the linker's default search path
//                           (for example /usr/local/lib), which lets the package be
//                           consumed as a versioned dependency.
//   COREZAR_NO_XCFRAMEWORK  When set to 1, ignore bindings/swift/XCFrameworks/CZarLib.xcframework.

import Foundation
import PackageDescription

let packageRoot = Context.packageDirectory
let environment = Context.environment
let nativeRoot = packageRoot + "/target/swift"

func isEnabled(_ name: String) -> Bool {
    guard let value = environment[name]?.lowercased() else { return false }
    return ["1", "true", "yes", "on"].contains(value)
}

/// Platforms for which `BuildCZarLib.sh` writes `target/swift/<directory>/`.
struct NativePlatform {
    let directory: String
    let platforms: [Platform]
    /// System libraries the Rust static library depends on, as reported by
    /// `rustc --print native-static-libs`.
    let libraries: [String]
    let frameworks: [String]
}

let applePlatforms: [Platform] = [.iOS, .tvOS, .watchOS, .visionOS, .macCatalyst]

let nativePlatforms: [NativePlatform] = [
    NativePlatform(
        directory: "macos", platforms: [.macOS],
        libraries: ["objc", "iconv"],
        frameworks: ["Foundation", "CoreFoundation", "IOKit", "OpenDirectory"]),
    NativePlatform(
        directory: "linux", platforms: [.linux],
        libraries: ["gcc_s", "util", "rt", "pthread", "m", "dl"],
        frameworks: []),
    NativePlatform(
        directory: "android", platforms: [.android],
        libraries: ["log", "dl", "m"],
        frameworks: []),
    NativePlatform(
        directory: "windows", platforms: [.windows],
        libraries: [
            "kernel32", "advapi32", "bcrypt", "ntdll", "userenv", "ws2_32", "dbghelp",
            "ole32", "oleaut32", "pdh", "powrprof", "psapi", "secur32", "iphlpapi", "netapi32",
            "shell32", "synchronization",
        ],
        frameworks: []),
    NativePlatform(
        directory: "wasi", platforms: [.wasi],
        libraries: [],
        frameworks: []),
]

/// Removes ANSI escape sequences (from coloured cargo output) and byte order
/// marks, which would otherwise end up inside library names.
func plainText(_ text: String) -> String {
    var result = String.UnicodeScalarView()
    var inEscape = false
    for scalar in text.unicodeScalars {
        if inEscape {
            // CSI sequences end with a byte in 0x40...0x7E other than "[".
            if (0x40...0x7E).contains(scalar.value) && scalar != "[" { inEscape = false }
            continue
        }
        if scalar == "\u{1B}" {
            inEscape = true
        } else if scalar != "\u{FEFF}" {
            result.append(scalar)
        }
    }
    return String(result)
}

/// Extra libraries recorded by the build script (`native-static-libs.txt`).
/// Missing files are ignored; the defaults above cover the supported targets.
func recordedLinkerSettings(in directory: String, condition: BuildSettingCondition?) -> [LinkerSetting] {
    let file = directory + "/native-static-libs.txt"
    guard let raw = try? String(contentsOfFile: file, encoding: .utf8) else { return [] }
    let text = plainText(raw)
    var libraries: [String] = []
    var frameworks: [String] = []
    var tokens = text.split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "\r" || $0 == "\t" })[...]
    while let token = tokens.popFirst() {
        if token == "-framework", let framework = tokens.popFirst() {
            frameworks.append(String(framework))
        } else if token.hasPrefix("-l"), token.count > 2 {
            libraries.append(String(token.dropFirst(2)))
        } else if token.hasSuffix(".lib"), !token.hasPrefix("/") {
            libraries.append(String(token.dropLast(4)))
        }
    }
    var seen = Set<String>()
    return libraries.filter { seen.insert("l:" + $0).inserted }.map { .linkedLibrary($0, condition) }
        + frameworks.filter { seen.insert("f:" + $0).inserted }.map { .linkedFramework($0, condition) }
}

let explicitLibraryDirectory = environment["COREZAR_LIB_DIR"].flatMap { $0.isEmpty ? nil : $0 }
let useSystemLibrary = isEnabled("COREZAR_USE_SYSTEM_LIB")
let xcframeworkPath = "bindings/swift/XCFrameworks/CZarLib.xcframework"

#if os(macOS)
let useXCFramework = explicitLibraryDirectory == nil && !useSystemLibrary && !isEnabled("COREZAR_NO_XCFRAMEWORK")
    && FileManager.default.fileExists(atPath: packageRoot + "/" + xcframeworkPath + "/Info.plist")
#else
let useXCFramework = false
#endif

var linkerSettings: [LinkerSetting] = []

func defaultLinkerSettings(_ native: NativePlatform, condition: BuildSettingCondition) -> [LinkerSetting] {
    native.libraries.map { .linkedLibrary($0, condition) } + native.frameworks.map { .linkedFramework($0, condition) }
}

/// The libraries recorded next to a library built by the scripts take
/// precedence; the defaults are used when there is no record. Recorded lists
/// matter on Linux, where glibc (`.linux`) and musl (the Static Linux SDK,
/// also `.linux`) need different system libraries.
func nativeLinkerSettings(in directory: String, for native: NativePlatform, condition: BuildSettingCondition)
    -> [LinkerSetting]
{
    let recorded = recordedLinkerSettings(in: directory, condition: condition)
    return recorded.isEmpty ? defaultLinkerSettings(native, condition: condition) : recorded
}

if let explicitLibraryDirectory, !useSystemLibrary {
    linkerSettings.append(.unsafeFlags(["-L", explicitLibraryDirectory]))
    let recorded = recordedLinkerSettings(in: explicitLibraryDirectory, condition: nil)
    if recorded.isEmpty {
        for native in nativePlatforms {
            linkerSettings += defaultLinkerSettings(native, condition: .when(platforms: native.platforms))
        }
    } else {
        linkerSettings += recorded
    }
} else {
    for native in nativePlatforms {
        let condition = BuildSettingCondition.when(platforms: native.platforms)
        if useSystemLibrary || (useXCFramework && native.directory == "macos") {
            linkerSettings += defaultLinkerSettings(native, condition: condition)
        } else {
            let directory = nativeRoot + "/" + native.directory
            linkerSettings.append(.unsafeFlags(["-L", directory], condition))
            linkerSettings += nativeLinkerSettings(in: directory, for: native, condition: condition)
        }
    }
}

// iOS, tvOS, watchOS, visionOS and Mac Catalyst link the XCFramework built by
// bindings/swift/Scripts/BuildXCFramework.sh (or COREZAR_LIB_DIR for a single slice).
let appleMobileCondition = BuildSettingCondition.when(platforms: applePlatforms)
linkerSettings += ["objc", "iconv"].map { .linkedLibrary($0, appleMobileCondition) }
linkerSettings += ["Foundation", "CoreFoundation"].map { .linkedFramework($0, appleMobileCondition) }
// sysinfo uses IOKit where the SDK provides it (not on tvOS or watchOS).
linkerSettings.append(.linkedFramework("IOKit", .when(platforms: [.iOS, .visionOS, .macCatalyst])))

let nativeTarget: Target =
    useXCFramework
    ? .binaryTarget(name: "CZarLib", path: xcframeworkPath)
    : .systemLibrary(name: "CZarLib", path: "bindings/swift/Sources/CZarLib")

let package = Package(
    name: "CoreZAR",
    platforms: [
        .macOS(.v11),
        .iOS(.v14),
        .tvOS(.v14),
        .watchOS(.v7),
        .visionOS(.v1),
        .macCatalyst(.v14),
    ],
    products: [
        .library(name: "CoreZAR", targets: ["CoreZAR"]),
    ],
    targets: [
        nativeTarget,
        // Single-threaded pthread symbols needed by the Rust standard library on
        // wasm32-wasip1 but missing from the Swift SDK's wasi-libc.
        .target(
            name: "CZarLibWASISupport",
            path: "bindings/swift/Sources/CZarLibWASISupport"
        ),
        .target(
            name: "CoreZAR",
            dependencies: [
                "CZarLib",
                .target(name: "CZarLibWASISupport", condition: .when(platforms: [.wasi])),
            ],
            path: "bindings/swift/Sources/CoreZAR",
            linkerSettings: linkerSettings
        ),
        .testTarget(
            name: "CoreZARTests",
            dependencies: ["CoreZAR"],
            path: "bindings/swift/Tests/CoreZARTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)

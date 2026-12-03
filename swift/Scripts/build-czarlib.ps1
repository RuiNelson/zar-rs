<#
.SYNOPSIS
Builds the czarlib static library from source for the CoreZAR Swift package on Windows.

.DESCRIPTION
Writes czarlib.lib and native-static-libs.txt to target\swift\windows (or -Output),
where Package.swift finds them. Swift on Windows uses the MSVC ABI, so the target
must be an *-pc-windows-msvc triple.

.EXAMPLE
pwsh swift\Scripts\build-czarlib.ps1
pwsh swift\Scripts\build-czarlib.ps1 -Target aarch64-pc-windows-msvc -Output target\swift\windows-arm64
#>
[CmdletBinding()]
param(
    # Rust target triple (default: the host triple).
    [string]$Target = "",
    # Build the debug profile instead of release.
    [switch]$DebugProfile,
    # Output directory (default: target\swift\windows). Point COREZAR_LIB_DIR at other directories.
    [string]$Output = "",
    # rustup toolchain name, e.g. nightly.
    [string]$Toolchain = "",
    # Extra arguments for cargo, e.g. --no-default-features.
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CargoArgs = @()
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$toolchainArgs = @()
if ($Toolchain) { $toolchainArgs = @("+$Toolchain") }

if (-not $Target) {
    $hostLine = (& rustc @toolchainArgs -vV) | Where-Object { $_ -like "host: *" }
    $Target = $hostLine.Substring(6).Trim()
}
if ($Target -notlike "*-windows-msvc") {
    throw "Swift on Windows uses the MSVC ABI; use an *-pc-windows-msvc target (got '$Target')."
}

$profileName = if ($DebugProfile) { "debug" } else { "release" }
if (-not $Output) { $Output = Join-Path $Root "target\swift\windows" }
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }

$cargoArgs = @($toolchainArgs) + @("rustc", "--locked", "-p", "czarlib", "--crate-type", "staticlib", "--target", $Target)
if (-not $DebugProfile) { $cargoArgs += "--release" }
$cargoArgs += $CargoArgs
$cargoArgs += @("--", "--print", "native-static-libs")

Write-Host "==> Building czarlib ($profileName) for $Target"
Push-Location $Root
try {
    $log = & cargo @cargoArgs 2>&1 | ForEach-Object { $_.ToString() } | Tee-Object -Variable lines
    if ($LASTEXITCODE -ne 0) { throw "cargo failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $Output | Out-Null
Copy-Item (Join-Path $targetDir "$Target\$profileName\czarlib.lib") (Join-Path $Output "czarlib.lib") -Force

$note = $lines | Where-Object { $_ -match "native-static-libs: (.*)$" } | Select-Object -Last 1
if ($note -and ($note -match "native-static-libs: (.*)$")) {
    Set-Content -Path (Join-Path $Output "native-static-libs.txt") -Value $Matches[1] -Encoding utf8
} elseif (-not (Test-Path (Join-Path $Output "native-static-libs.txt"))) {
    Write-Warning "rustc did not report native-static-libs; using the defaults in Package.swift"
}

Write-Host "==> czarlib for $Target is in $Output"
if ((Resolve-Path $Output).Path -ne (Join-Path $Root "target\swift\windows")) {
    Write-Host "    Set COREZAR_LIB_DIR=$Output when building the Swift package."
}

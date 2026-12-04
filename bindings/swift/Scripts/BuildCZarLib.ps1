<#
.SYNOPSIS
Builds the czarlib static library from source for the CoreZAR Swift package on Windows.

.DESCRIPTION
Writes czarlib.lib and native-static-libs.txt to target\swift\windows (or -Output),
where Package.swift finds them. Swift on Windows uses the MSVC ABI, so the target
must be an *-pc-windows-msvc triple.

.EXAMPLE
pwsh bindings\swift\Scripts\BuildCZarLib.ps1
pwsh bindings\swift\Scripts\BuildCZarLib.ps1 -Target aarch64-pc-windows-msvc -Output target\swift\windows-arm64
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
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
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

# PowerShell variable names are case-insensitive: this list must not be called
# $cargoArgs, which would be the -CargoArgs parameter itself.
$cargoCommand = @($toolchainArgs) + @("rustc", "--locked", "-p", "czarlib", "--crate-type", "staticlib", "--target", $Target)
if (-not $DebugProfile) { $cargoCommand += "--release" }
$cargoCommand += $CargoArgs
$cargoCommand += @("--", "--print", "native-static-libs")

Write-Host "==> Building czarlib ($profileName) for $Target"
# Show cargo's output as it runs and keep a copy to find rustc's note. cargo
# writes progress to stderr, which must not stop the script.
$lines = [System.Collections.Generic.List[string]]::new()
$previousPreference = $ErrorActionPreference
$ErrorActionPreference = "Continue"
Push-Location $Root
try {
    & cargo @cargoCommand 2>&1 | ForEach-Object {
        $line = $_.ToString()
        $lines.Add($line)
        Write-Host $line
    }
    $exitCode = $LASTEXITCODE
} finally {
    Pop-Location
    $ErrorActionPreference = $previousPreference
}
if ($exitCode -ne 0) { throw "cargo failed with exit code $exitCode" }

New-Item -ItemType Directory -Force -Path $Output | Out-Null
Copy-Item (Join-Path $targetDir "$Target\$profileName\czarlib.lib") (Join-Path $Output "czarlib.lib") -Force

# Remove colour codes (CARGO_TERM_COLOR=always) before reading the library list.
$note = $lines | ForEach-Object { $_ -replace "\e\[[0-9;]*[A-Za-z]", "" } |
    Where-Object { $_ -match "native-static-libs: (.*)$" } | Select-Object -Last 1
if ($note -and ($note -match "native-static-libs: (.*)$")) {
    # Plain ASCII: Windows PowerShell's utf8 encoding would add a byte order mark.
    [System.IO.File]::WriteAllText((Join-Path $Output "native-static-libs.txt"), $Matches[1].Trim() + "`n")
} elseif (-not (Test-Path (Join-Path $Output "native-static-libs.txt"))) {
    Write-Warning "rustc did not report native-static-libs; using the defaults in Package.swift"
}

# Some crates link an import library that ships inside the crate: windows-targets
# (pulled in by ring on aarch64) needs windows.0.52.0.lib from the windows_*_msvc
# crates. Cargo adds that directory to its own link search path only, so copy the
# libraries rustc lists into $Output, which Package.swift passes to the linker.
$recordedFile = Join-Path $Output "native-static-libs.txt"
if (Test-Path $recordedFile) {
    $recorded = (Get-Content $recordedFile -Raw) -split "\s+" | Where-Object { $_ -like "windows*.lib" }
    if ($recorded) {
        Push-Location $Root
        $packages = @()
        try {
            $metadataText = & cargo @toolchainArgs metadata --locked --format-version 1 --filter-platform $Target 2>$null | Out-String
            $packages = ($metadataText | ConvertFrom-Json).packages | Where-Object { $_.name -like "windows_*" }
        } catch {
            Write-Warning "cargo metadata failed: $($_.Exception.Message)"
        } finally {
            Pop-Location
        }
        foreach ($package in $packages) {
            $libDirectory = Join-Path (Split-Path $package.manifest_path) "lib"
            if (-not (Test-Path $libDirectory)) { continue }
            Get-ChildItem $libDirectory -Filter "*.lib" |
                Where-Object { $recorded -contains $_.Name } |
                ForEach-Object { Copy-Item $_.FullName (Join-Path $Output $_.Name) -Force }
        }
        foreach ($name in $recorded) {
            if (-not (Test-Path (Join-Path $Output $name))) {
                Write-Warning "$name was not found in the windows_* crates; linking may fail"
            }
        }
    }
}

Write-Host "==> czarlib for $Target is in $Output"
if ((Resolve-Path $Output).Path -ne (Join-Path $Root "target\swift\windows")) {
    Write-Host "    Set COREZAR_LIB_DIR=$Output when building the Swift package."
}

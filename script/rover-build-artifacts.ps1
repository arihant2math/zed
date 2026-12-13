# Builds release `zed` and `rover-lsp` and packages them into target/rover-artifacts/ as a .zip.
# The Windows counterpart of script/rover-build-artifacts.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Set-Location (Resolve-Path "$PSScriptRoot/..")
$root = (Get-Location).Path

$platform = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
    "X64" { "windows-x86_64" }
    "Arm64" { "windows-aarch64" }
    default { throw "Unsupported architecture" }
}

$sha = git rev-parse --short=10 HEAD
$name = "zed-rover-$sha-$platform"
$outDir = Join-Path $root "target/rover-artifacts"
$zedTargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$roverTargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "rover/target" }

# Faster than the shipping profile (no debug info, no cross-crate LTO); fine for per-commit builds.
$releaseConfig = @(
    "--config", "profile.release.debug=false",
    "--config", "profile.release.lto=false",
    "--config", "profile.release.codegen-units=16"
)

$env:RELEASE_VERSION = & "$PSScriptRoot/get-crate-version.ps1" zed

Write-Output "Building zed $env:RELEASE_VERSION ($sha)"
cargo build --release @releaseConfig --package zed --package cli

Write-Output "Building rover-lsp"
Push-Location rover
try {
    cargo build --release --package rover-lsp
}
finally {
    Pop-Location
}

if (Test-Path $outDir) {
    Remove-Item -Recurse -Force $outDir
}
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$stageDir = Join-Path ([System.IO.Path]::GetTempPath()) ([System.IO.Path]::GetRandomFileName())

try {
    # The installed Zed layout: the CLI in bin\ finds ..\Zed.exe, and the Rover adapter finds
    # rover-lsp.exe next to Zed.exe.
    $appDir = Join-Path $stageDir "zed-rover"
    New-Item -ItemType Directory -Force -Path (Join-Path $appDir "bin") | Out-Null
    Copy-Item (Join-Path $zedTargetDir "release/zed.exe") (Join-Path $appDir "Zed.exe")
    Copy-Item (Join-Path $zedTargetDir "release/cli.exe") (Join-Path $appDir "bin/zed.exe")
    Copy-Item (Join-Path $roverTargetDir "release/rover-lsp.exe") (Join-Path $appDir "rover-lsp.exe")

    & (Join-Path $appDir "bin/zed.exe") --version
    & (Join-Path $appDir "rover-lsp.exe") --version

    $archive = Join-Path $outDir "$name.zip"
    Compress-Archive -Path $appDir -DestinationPath $archive -Force
    Write-Output "Created $archive"
}
finally {
    Remove-Item -Recurse -Force $stageDir -ErrorAction SilentlyContinue
}

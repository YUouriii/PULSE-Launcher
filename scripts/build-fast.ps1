# A fast iteration build of the runtime: release optimization without the
# whole-program fat LTO, in its own target folder.
#
# It is not a production build. Its output lives in target\fast and is never
# packaged, and without PULSE_BUILD_ID the binary reports `dev`.
#
# Why this is a script and not a Cargo profile: profiles live in the workspace
# Cargo.toml, and that file is part of the shader translation identity
# (crates/larp-shader/translation_format.rs INPUTS). Adding a profile there
# would change every user's shader cache key.
#
# The release profile is passed through env overrides for this process only;
# no file is changed. The production profile stays exactly as it is.
#
# Examples (PowerShell):
#   .\scripts\build-fast.ps1
#   .\scripts\build-fast.ps1 -CargoArgs @('test','--release','-p','larp-gpu','--lib','--no-run')
#   .\scripts\build-fast.ps1 -CargoArgs @('build','--release','-p','larp','--target','x86_64-pc-windows-msvc')
#   .\scripts\build-fast.ps1 -Sccache
[CmdletBinding()]
param(
    [string]$Target = 'x86_64-pc-windows-msvc',
    # Reuse sccache's compiled crates across target folders. It pays for a
    # wiped or switched checkout, not for a warm one, where it only adds
    # wrapper overhead on misses.
    [switch]$Sccache,
    [string[]]$CargoArgs
)

$ErrorActionPreference = 'Stop'
$repo = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
Push-Location $repo
try {
    $env:CARGO_TARGET_DIR = Join-Path $repo 'target\fast'
    # Thin LTO and 16 codegen units: most of the cross-crate optimization,
    # far less whole-program work than fat LTO with one unit.
    $env:CARGO_PROFILE_RELEASE_LTO = 'thin'
    $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16'
    $env:CARGO_PROFILE_RELEASE_DEBUG = 'line-tables-only'
    if ($Sccache) {
        if (-not (Get-Command sccache -ErrorAction SilentlyContinue)) { throw 'sccache is not on PATH' }
        $env:RUSTC_WRAPPER = 'sccache'
        # sccache does not see units that Cargo keeps incremental.
        $env:CARGO_INCREMENTAL = '0'
    }
    if (-not $CargoArgs) {
        $CargoArgs = @('build', '--release', '--locked', '-p', 'larp', '--target', $Target)
    }
    Write-Host "cargo $($CargoArgs -join ' ')"
    Write-Host 'fast profile: thin LTO, 16 codegen units, target\fast (not a production build)'
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($CargoArgs -join ' ') failed with exit $LASTEXITCODE"
    }
} finally {
    foreach ($name in 'CARGO_TARGET_DIR', 'CARGO_PROFILE_RELEASE_LTO', 'CARGO_PROFILE_RELEASE_CODEGEN_UNITS', 'CARGO_PROFILE_RELEASE_DEBUG', 'RUSTC_WRAPPER', 'CARGO_INCREMENTAL') {
        Remove-Item "Env:$name" -ErrorAction SilentlyContinue
    }
    Pop-Location
}

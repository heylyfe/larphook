# Build LarpHook on Windows x64 with the pinned toolchain.
# Usage: powershell -ExecutionPolicy Bypass -File tools\build.ps1 [-SkipTests]

param(
    [switch]$SkipTests
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    Write-Host '== toolchain =='
    rustc --version
    cargo --version

    Write-Host '== format check =='
    cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { throw 'cargo fmt failed' }

    Write-Host '== clippy =='
    cargo clippy --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'clippy failed' }

    if (-not $SkipTests) {
        Write-Host '== tests =='
        cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw 'tests failed' }
    }

    Write-Host '== release build =='
    cargo build --workspace --release -p larphook-dll -p larphook-cli
    if ($LASTEXITCODE -ne 0) { throw 'release build failed' }

    $mods = Join-Path $root 'package\mods'
    $tools = Join-Path $root 'package\tools'
    New-Item -ItemType Directory -Force -Path $mods, $tools | Out-Null
    Copy-Item (Join-Path $root 'target\release\LarpHook.dll') (Join-Path $mods 'LarpHook.dll') -Force
    Copy-Item (Join-Path $root 'target\release\larphook-cli.exe') (Join-Path $tools 'larphook-cli.exe') -Force

    $sumFile = Join-Path $root 'SHA256SUMS.txt'
    $lines = @()
    foreach ($file in @(
        (Join-Path $mods 'LarpHook.dll'),
        (Join-Path $tools 'larphook-cli.exe')
    )) {
        $hash = (Get-FileHash -Algorithm SHA256 -Path $file).Hash.ToLowerInvariant()
        $relative = [System.IO.Path]::GetRelativePath($root, $file).Replace('\', '/')
        $lines += "$hash  $relative"
    }
    Set-Content -Path $sumFile -Value $lines -Encoding ascii

    Write-Host ''
    Write-Host "Built LarpHook.dll into $mods"
    Write-Host "Checksums: $sumFile"
    Write-Host 'Next: tools\install.ps1 -LarpRoot "C:\path\to\Larp"'
}
finally {
    Pop-Location
}

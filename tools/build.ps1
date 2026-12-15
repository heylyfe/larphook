# Build LarpHook on Windows x64 with the pinned Rust toolchain.
# Works in Windows PowerShell 5.1 (no bash, no pwsh needed).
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

    # The in-process Windows DLL test loads the real built DLL. Build the debug
    # cdylib first and name it for the test; plain `cargo test` does not make a
    # cdylib file for a cdylib-only crate.
    Write-Host '== debug DLL for the in-process test =='
    cargo build -p larphook-dll
    if ($LASTEXITCODE -ne 0) { throw 'debug DLL build failed' }
    $debugDll = Join-Path $root 'target\debug\larphook.dll'
    if (-not (Test-Path -LiteralPath $debugDll)) {
        throw "expected $debugDll after cargo build -p larphook-dll"
    }
    $env:LARPHOOK_TEST_DLL = $debugDll

    if (-not $SkipTests) {
        Write-Host '== tests =='
        cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw 'tests failed' }
    }
    Remove-Item Env:LARPHOOK_TEST_DLL -ErrorAction SilentlyContinue

    Write-Host '== release build =='
    cargo build --workspace --release -p larphook-dll -p larphook-cli
    if ($LASTEXITCODE -ne 0) { throw 'release build failed' }

    $mods = Join-Path $root 'package\mods'
    $tools = Join-Path $root 'package\tools'
    New-Item -ItemType Directory -Force -Path $mods, $tools | Out-Null
    $modDll = Join-Path $mods 'larphook.dll'
    $toolCli = Join-Path $tools 'larphook-cli.exe'
    Copy-Item (Join-Path $root 'target\release\larphook.dll') $modDll -Force
    Copy-Item (Join-Path $root 'target\release\larphook-cli.exe') $toolCli -Force

    $sumFile = Join-Path $root 'SHA256SUMS.txt'
    $lines = @()
    foreach ($file in @($modDll, $toolCli)) {
        $hash = (Get-FileHash -Algorithm SHA256 -Path $file).Hash.ToLowerInvariant()
        $full = [System.IO.Path]::GetFullPath($file)
        $base = [System.IO.Path]::GetFullPath($root).TrimEnd('\', '/')
        $relative = $full.Substring($base.Length).TrimStart('\', '/').Replace('\', '/')
        $lines += "$hash  $relative"
    }
    Set-Content -Path $sumFile -Value $lines -Encoding Ascii

    Write-Host ''
    Write-Host "Built larphook.dll into $mods"
    Write-Host "Checksums: $sumFile"
    Write-Host 'Next: powershell -ExecutionPolicy Bypass -File tools\install.ps1 -LarpRoot "C:\path\to\Larp"'
}
finally {
    Remove-Item Env:LARPHOOK_TEST_DLL -ErrorAction SilentlyContinue
    Pop-Location
}

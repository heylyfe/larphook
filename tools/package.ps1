# Build the release zip for Windows x64: the loader, the CLI, the docs, the
# three samples and a plain README.txt. Prints the size and the SHA-256.
#
#   pwsh tools/package.ps1 -OutDir dist
#
# Run it after `cargo build --release -p larphook-dll -p larphook-cli` on a
# Windows machine, or let the Package workflow do both on a published release.
[CmdletBinding()]
param(
    [string]$OutDir = "dist",
    [string]$ReleaseDir = "target/release",
    [string]$Version = ""
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Version) {
    $found = Select-String -Path "Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1
    if (-not $found) { throw "Cargo.toml has no workspace version" }
    $Version = $found.Matches[0].Groups[1].Value
}

$dll = Join-Path $ReleaseDir "LarpHook.dll"
$cli = Join-Path $ReleaseDir "larphook-cli.exe"
foreach ($file in @($dll, $cli)) {
    if (-not (Test-Path $file)) {
        throw "$file is missing: run cargo build --release -p larphook-dll -p larphook-cli first"
    }
}

$name = "larphook-$Version-win64"
$stage = Join-Path $OutDir $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item $dll $stage
Copy-Item $cli $stage
Copy-Item "docs" (Join-Path $stage "docs") -Recurse
foreach ($sample in @("settings-menu", "event-loop", "asset-permission")) {
    Copy-Item "samples/$sample" (Join-Path $stage "samples/$sample") -Recurse
}

$readme = @"
LarpHook $Version for Windows x64

LarpHook is a mod loader for LarpCity. LarpHook.dll loads through the game's
own mods directory, runs Lua mods in a sandbox and gives them a small API. The
larphook-cli program checks an installation, packs and signs mods, and writes a
new mod from a template.

This loader does not work with LarpCity yet. It builds, its tests pass and the
Windows DLL loads, but no in-game session has been tested: the game has no
verified hook for the events, drawing and input calls that are still missing.
Treat this zip as a development preview.

What is in this zip
  LarpHook.dll      the loader, for the mods folder of the game
  larphook-cli.exe  the command-line tool
  docs\             guides, the API reference and what is still missing
  samples\          three small mods that load, run and unload cleanly

Check an installation
  larphook-cli.exe doctor --root C:\Larp

  doctor reads only. It prints the game folder, the executable hash, the
  loader version, compatibility.toml, every package and the last log lines.
  A line marked FAIL ends with "To fix: ...". The exit code is 2 when
  something fails.

Read the log
  larphook-cli.exe logs --root C:\Larp --tail 50

Start a new mod
  larphook-cli.exe new example.hud --dir C:\Dev\mods

Licence: GPL-3.0-or-later. This build is not code signed.
"@
Set-Content -Path (Join-Path $stage "README.txt") -Value $readme -Encoding utf8NoBOM

$zip = Join-Path $OutDir "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$size = (Get-Item $zip).Length
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "wrote $zip"
Write-Host ("size   {0:N0} bytes ({1:N2} MiB)" -f $size, ($size / 1MB))
Write-Host "sha256 $hash"

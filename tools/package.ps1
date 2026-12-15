# Build the release zip for Windows x64: the loader, the CLI, the docs, the
# three samples and a plain README.txt. Prints the size and the SHA-256.
#
#   powershell -ExecutionPolicy Bypass -File tools\package.ps1 -OutDir dist
#
# Works in Windows PowerShell 5.1. Run it after build.ps1 on a Windows machine,
# or let the Package workflow do both on a published release.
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

$dll = Join-Path $ReleaseDir "larphook.dll"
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
$hookStage = Join-Path $stage "LarpHook"
New-Item -ItemType Directory -Force -Path $hookStage | Out-Null
Copy-Item "package\mods\LarpHook\config.toml" $hookStage
Copy-Item "package\mods\LarpHook\compatibility.toml" $hookStage
Copy-Item "tools\install.ps1" (Join-Path $stage "install.ps1")
Copy-Item "tools\uninstall.ps1" (Join-Path $stage "uninstall.ps1")
Copy-Item "docs" (Join-Path $stage "docs") -Recurse
foreach ($sample in @("settings-menu", "event-loop", "asset-permission")) {
    Copy-Item "samples/$sample" (Join-Path $stage "samples/$sample") -Recurse
}

$readme = @"
LarpHook $Version for Windows x64

LarpHook is a mod loader for LarpCity. larphook.dll starts inside the game
process because LarpCity loads every .dll in Larp\mods at startup. The loader
discovers and starts the mods in Larp\mods\LarpHook\packages, writes its log to
Larp\mods\LarpHook\logs\larphook.log, and runs Lua mods in a sandbox with a
small API. The larphook-cli program checks an installation, installs, lists,
disables and removes mods, packs and signs them, and runs them without the game.

What works in LarpCity today
  Loading, logging, Lua mods, events, timers, storage, config, packages,
  signing checks, hot reload and the C ABI for native packages.
  LarpCity gives mods no callbacks yet: no drawing, no sound, no prompts on
  screen, no frame tick, no input and no player or world state. Calls that
  need those stay refused or do nothing, and the game keeps running.

What is in this zip
  larphook.dll      the loader, for Larp\mods\
  larphook-cli.exe  the command-line tool
  install.ps1       copies the loader into a Larp folder with a backup record
  uninstall.ps1     removes the files that install.ps1 recorded
  LarpHook\         config.toml and compatibility.toml for Larp\mods\LarpHook\
  docs\             guides, the API reference and what is still missing
  samples\          three small mods that load, run and unload cleanly

Install into LarpCity (PowerShell; close the game first)
  1. Unpack this zip into a folder you can open in PowerShell, for example
     C:\larphook.
  2. In that folder, run:
       powershell -ExecutionPolicy Bypass -File .\install.ps1 -LarpRoot "C:\Larp"
     It refuses while the game runs, backs up replaced files and never edits
     game files. To copy by hand instead:
       New-Item -ItemType Directory -Force -Path "C:\Larp\mods\LarpHook\packages"
       Copy-Item .\larphook.dll "C:\Larp\mods\larphook.dll" -Force
       Copy-Item .\LarpHook\config.toml "C:\Larp\mods\LarpHook\config.toml"
       Copy-Item .\LarpHook\compatibility.toml "C:\Larp\mods\LarpHook\compatibility.toml" -Force
     If you edited config.toml before, keep your copy and only add
     compatibility.toml.
  3. Put each mod folder into C:\Larp\mods\LarpHook\packages\<mod folder>\
     (the samples folder holds three working mods; copy samples\event-loop
     to C:\Larp\mods\LarpHook\packages\event-loop).
  4. Run .\larphook-cli.exe --root C:\Larp doctor to check the installation.
  5. Start LarpCity with larp.exe run <game exe> --execute (or the usual
     launcher). LARP_NO_MODS=1 still turns every mod off.
  6. Read C:\Larp\mods\LarpHook\logs\larphook.log or run
     .\larphook-cli.exe --root C:\Larp logs --tail 50

Check an installation
  larphook-cli.exe doctor --root C:\Larp

  doctor reads only. It prints the game folder, the executable hash, the
  loader version, compatibility.toml, every package and the last log lines.
  A line marked FAIL ends with "To fix: ...". The exit code is 2 when
  something fails.

Install a package
  larphook-cli.exe --root C:\Larp install my-mod-1.0.0.larpmod --yes

Start a new mod
  larphook-cli.exe new example.hud --dir C:\Dev\mods

Test a mod without the game
  larphook-cli.exe run --root samples\event-loop --seconds 3
  larphook-cli.exe mock samples\event-loop --seconds 1

Licence: GPL-3.0-or-later. This build is not code signed.
"@
$readmePath = Join-Path $stage "README.txt"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($readmePath, $readme, $utf8NoBom)

$zip = Join-Path $OutDir "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$size = (Get-Item $zip).Length
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "wrote $zip"
Write-Host ("size   {0:N0} bytes ({1:N2} MiB)" -f $size, ($size / 1MB))
Write-Host "sha256 $hash"

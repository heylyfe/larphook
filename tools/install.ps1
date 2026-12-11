# Install LarpHook into a LarpCity folder.
# Usage: powershell -ExecutionPolicy Bypass -File tools\install.ps1 -LarpRoot "C:\Larp"
#
# Safe behaviour: refuses while larp is running, backs up replaced files, never
# touches other mods, and records every installed path for uninstall.

param(
    [Parameter(Mandatory = $true)][string]$LarpRoot,
    [string]$Source = (Join-Path (Split-Path -Parent $PSScriptRoot) 'package\mods')
)

$ErrorActionPreference = 'Stop'

$LarpRoot = (Resolve-Path -LiteralPath $LarpRoot).Path
$Source = (Resolve-Path -LiteralPath $Source).Path

if (Get-Process -Name 'larp' -ErrorAction SilentlyContinue) {
    throw 'Close LarpCity first. Files are not replaced while the game runs.'
}
if (-not (Test-Path -LiteralPath (Join-Path $LarpRoot 'bin\larp.exe'))) {
    throw "No bin\larp.exe in $LarpRoot. Point -LarpRoot at the Larp folder."
}
if (-not (Test-Path -LiteralPath (Join-Path $Source 'LarpHook.dll'))) {
    throw "LarpHook.dll not found in $Source. Run tools\build.ps1 first."
}

$mods = Join-Path $LarpRoot 'mods'
$hook = Join-Path $mods 'LarpHook'
New-Item -ItemType Directory -Force -Path $mods, $hook | Out-Null

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$backup = Join-Path $hook ".install-backup-$stamp"
New-Item -ItemType Directory -Force -Path $backup | Out-Null

$installed = New-Object System.Collections.Generic.List[string]

function Copy-Managed([string]$from, [string]$to) {
    if (Test-Path -LiteralPath $to) {
        $relative = [System.IO.Path]::GetRelativePath($LarpRoot, $to)
        $backupPath = Join-Path $backup $relative
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $backupPath) | Out-Null
        Copy-Item -LiteralPath $to -Destination $backupPath -Force
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $to) | Out-Null
    Copy-Item -LiteralPath $from -Destination $to -Force
    $installed.Add([System.IO.Path]::GetRelativePath($LarpRoot, $to))
}

Copy-Managed (Join-Path $Source 'LarpHook.dll') (Join-Path $mods 'LarpHook.dll')

# config.toml is the user's file: create it only when absent.
$config = Join-Path $hook 'config.toml'
if (-not (Test-Path -LiteralPath $config)) {
    Copy-Item -LiteralPath (Join-Path $Source 'LarpHook\config.toml') -Destination $config
    $installed.Add([System.IO.Path]::GetRelativePath($LarpRoot, $config))
}

$compat = Join-Path $hook 'compatibility.toml'
if ((Test-Path -LiteralPath (Join-Path $Source 'LarpHook\compatibility.toml'))) {
    Copy-Managed (Join-Path $Source 'LarpHook\compatibility.toml') $compat
}

foreach ($folder in @('packages', 'data', 'logs', 'cache')) {
    New-Item -ItemType Directory -Force -Path (Join-Path $hook $folder) | Out-Null
}

$record = Join-Path $hook '.installed-files.txt'
$installed | Set-Content -Path $record -Encoding utf8
Add-Content -Path $record -Value 'mods/LarpHook/.installed-files.txt'

Write-Host "Installed LarpHook into $LarpRoot"
Write-Host "Backups: $backup"
Write-Host "Record:  $record"
Write-Host 'Start LarpCity with: larp.exe run <game exe> --execute'

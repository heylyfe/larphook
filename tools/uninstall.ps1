# Remove LarpHook files that this toolkit installed.
# Usage: powershell -ExecutionPolicy Bypass -File tools\uninstall.ps1 -LarpRoot "C:\Larp" [-PurgeData] [-RestoreBackup]

param(
    [Parameter(Mandatory = $true)][string]$LarpRoot,
    [switch]$PurgeData,
    [switch]$RestoreBackup
)

$ErrorActionPreference = 'Stop'

$LarpRoot = (Resolve-Path -LiteralPath $LarpRoot).Path
if (Get-Process -Name 'larp' -ErrorAction SilentlyContinue) {
    throw 'Close LarpCity first.'
}

$hook = Join-Path $LarpRoot 'mods\LarpHook'
$record = Join-Path $hook '.installed-files.txt'
if (-not (Test-Path -LiteralPath $record)) {
    throw "No install record at $record. Nothing is removed."
}

$removed = 0
foreach ($line in Get-Content -LiteralPath $record) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    $target = [System.IO.Path]::GetFullPath((Join-Path $LarpRoot $line))
    if (-not $target.StartsWith($LarpRoot + [System.IO.Path]::DirectorySeparatorChar)) {
        Write-Warning "Refused path outside the Larp folder: $line"
        continue
    }
    if (Test-Path -LiteralPath $target) {
        Remove-Item -LiteralPath $target -Force
        $removed++
    }
}
Write-Host "Removed $removed file(s)."

if ($PurgeData) {
    foreach ($folder in @('data', 'cache', 'logs')) {
        $path = Join-Path $hook $folder
        if (Test-Path -LiteralPath $path) {
            Remove-Item -LiteralPath $path -Recurse -Force
        }
    }
    Write-Host 'Purged data, cache and logs.'
}

if ($RestoreBackup) {
    $backups = Get-ChildItem -LiteralPath $hook -Directory -Filter '.install-backup-*' -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending
    if ($backups.Count -gt 0) {
        $latest = $backups[0].FullName
        Get-ChildItem -LiteralPath $latest -Recurse -File | ForEach-Object {
            $relative = [System.IO.Path]::GetRelativePath($latest, $_.FullName)
            $target = Join-Path $LarpRoot $relative
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
            Copy-Item -LiteralPath $_.FullName -Destination $target -Force
        }
        Write-Host "Restored files from $latest"
    } else {
        Write-Warning 'No backup folder found.'
    }
}

Write-Host 'Uninstall complete.'

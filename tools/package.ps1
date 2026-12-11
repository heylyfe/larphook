# Build a release ZIP for LarpHook.
# Usage: powershell -ExecutionPolicy Bypass -File tools\package.ps1

param(
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if ([string]::IsNullOrWhiteSpace($Version)) {
        $manifest = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw
        if ($manifest -match 'version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"') {
            $Version = $Matches[1]
        } else {
            throw 'Could not read the workspace version from Cargo.toml.'
        }
    }

    & (Join-Path $PSScriptRoot 'build.ps1')

    $name = "LarpHook-v$Version"
    $staging = Join-Path $root "dist\$name"
    $zipPath = Join-Path $root "dist\$name-win64.zip"
    if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $staging | Out-Null

    Copy-Item -LiteralPath (Join-Path $root 'package\mods') -Destination (Join-Path $staging 'mods') -Recurse
    New-Item -ItemType Directory -Force -Path (Join-Path $staging 'tools') | Out-Null
    foreach ($file in @('larphook-cli.exe', 'install.ps1', 'uninstall.ps1')) {
        Copy-Item -LiteralPath (Join-Path $root "package\tools\$file") -Destination (Join-Path $staging 'tools') -Force -ErrorAction SilentlyContinue
    }
    foreach ($file in @('install.ps1', 'uninstall.ps1')) {
        Copy-Item -LiteralPath (Join-Path $root "tools\$file") -Destination (Join-Path $staging 'tools') -Force
    }
    Copy-Item -LiteralPath (Join-Path $root 'sdk') -Destination (Join-Path $staging 'sdk') -Recurse
    Copy-Item -LiteralPath (Join-Path $root 'examples') -Destination (Join-Path $staging 'examples') -Recurse
    Copy-Item -LiteralPath (Join-Path $root 'docs') -Destination (Join-Path $staging 'docs') -Recurse
    foreach ($file in @('README.md', 'CHANGELOG.md', 'LICENSE', 'THIRD_PARTY_LICENSES.txt')) {
        Copy-Item -LiteralPath (Join-Path $root $file) -Destination $staging -Force
    }

    $sums = @()
    Get-ChildItem -LiteralPath $staging -Recurse -File | ForEach-Object {
        $hash = (Get-FileHash -Algorithm SHA256 -Path $_.FullName).Hash.ToLowerInvariant()
        $relative = [System.IO.Path]::GetRelativePath($staging, $_.FullName).Replace('\', '/')
        $sums += "$hash  $relative"
    }
    $sums | Set-Content -Path (Join-Path $staging 'SHA256SUMS.txt') -Encoding ascii

    if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path (Join-Path $staging '*') -DestinationPath $zipPath -CompressionLevel Optimal
    Write-Host "Package: $zipPath"
}
finally {
    Pop-Location
}

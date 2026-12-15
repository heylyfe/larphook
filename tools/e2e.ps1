# End-to-end check of the Windows build and CLI without bash.
# Never starts LarpCity and never touches a real game folder: it builds a fake
# Larp layout in a temporary folder.
# Usage: powershell -ExecutionPolicy Bypass -File tools\e2e.ps1
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root 'package\tools\larphook-cli.exe'
$source = Join-Path $root 'package\mods'
$installer = Join-Path $root 'tools\install.ps1'

foreach ($required in @($cli, (Join-Path $source 'larphook.dll'))) {
    if (-not (Test-Path -LiteralPath $required)) {
        throw "$required is missing. Run build.ps1 first."
    }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("larphook-e2e-" + [guid]::NewGuid().ToString('N'))
$larp = Join-Path $work 'Larp'
New-Item -ItemType Directory -Force -Path (Join-Path $larp 'bin') | Out-Null
[System.IO.File]::WriteAllBytes((Join-Path $larp 'bin\larp.exe'), [byte[]]@())
$state = Join-Path $work 'mock-state'
$packFile = Join-Path $work 'sample.event-loop-1.0.0.larpmod'

function Invoke-Larphook {
    param(
        [string]$Step,
        [string[]]$Arguments,
        [string[]]$Expect = @(),
        [int]$ExitCode = 0
    )
    Write-Host "== $Step =="
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $output = & $cli @Arguments 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $ErrorActionPreference = $previous
    $text = $output -join "`n"
    Write-Host $text
    if ($code -ne $ExitCode) {
        throw "$Step`: exit code $code, expected $ExitCode`n$text"
    }
    foreach ($needle in $Expect) {
        if (-not $text.Contains($needle)) {
            throw "$Step`: output does not contain '$needle'`n$text"
        }
    }
}

try {
    Write-Host '== install.ps1 =='
    & powershell -NoProfile -ExecutionPolicy Bypass -File $installer -LarpRoot $larp -Source $source
    if ($LASTEXITCODE -ne 0) { throw 'install.ps1 failed' }
    if (-not (Test-Path -LiteralPath (Join-Path $larp 'mods\larphook.dll'))) {
        throw 'install.ps1 did not copy larphook.dll'
    }

    Invoke-Larphook -Step 'doctor' -Arguments @('--root', $larp, 'doctor') `
        -Expect @('[ OK ] loader build', 'larphook.dll', '0 failure(s)')

    Invoke-Larphook -Step 'mods pack' -Arguments @('mods', 'pack', (Join-Path $root 'samples\event-loop'), '--output', $packFile) `
        -Expect @('wrote ')

    Invoke-Larphook -Step 'install' -Arguments @('--root', $larp, 'install', $packFile, '--yes') `
        -Expect @('installed sample.event-loop', 'loads now    yes')

    Invoke-Larphook -Step 'ls' -Arguments @('--root', $larp, 'ls') `
        -Expect @('sample.event-loop', '1 package(s): 1 would load, 0 would not')

    Invoke-Larphook -Step 'run' -Arguments @('--root', $larp, 'run', '--seconds', '2') `
        -Expect @('event loop ready in', 'loop tick 1', 'unload sample.event-loop', 'exit 0: clean')

    Invoke-Larphook -Step 'mock' -Arguments @(
        'mock', (Join-Path $root 'examples\mock-demo'),
        '--values', (Join-Path $root 'examples\mock-demo\scene.toml'),
        '--input', (Join-Path $root 'examples\mock-demo\input.txt'),
        '--seconds', '1', '--state', $state) `
        -Expect @('summary:', 'exit 0: clean')

    Write-Host 'E2E passed: install.ps1, doctor, install, ls, run, mock'
}
finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

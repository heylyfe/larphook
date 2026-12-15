# One-step Windows build for LarpHook: format check, clippy, tests and the
# release DLL and CLI. Works in Windows PowerShell 5.1 with no other tools.
#
# Usage: powershell -ExecutionPolicy Bypass -File build.ps1
#        powershell -ExecutionPolicy Bypass -File build.ps1 -SkipTests

$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'tools\build.ps1') @args
if (-not $?) { exit 1 }

# Builds an Inno Setup Windows installer (.exe) for an unpacked Moonframe or
# app folder. Uses Inno Setup 6 (preinstalled on windows-2025 GitHub runners).
param(
    [Parameter(Mandatory = $true)][string]$SourceDir,
    [Parameter(Mandatory = $true)][string]$AppName,
    [Parameter(Mandatory = $true)][string]$AppVersion,
    [Parameter(Mandatory = $true)][string]$AppExe,
    [Parameter(Mandatory = $true)][string]$AppId,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [Parameter(Mandatory = $true)][string]$OutputBaseFilename,
    [string]$AppURL = 'https://moonframe.dev'
)

$ErrorActionPreference = 'Stop'

$source = (Resolve-Path -LiteralPath $SourceDir).Path
if (-not (Test-Path -LiteralPath (Join-Path $source $AppExe))) {
    throw "Expected executable $AppExe inside $source"
}

$iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
if (-not $iscc) {
    foreach ($candidate in @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    )) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) {
            $iscc = $candidate
            break
        }
    }
}
if (-not $iscc) {
    throw 'Inno Setup (ISCC.exe) is not installed'
}

New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$out = (Resolve-Path -LiteralPath $OutputDir).Path
$iss = Join-Path $PSScriptRoot 'installer.iss'

# Inno Setup expects numeric AppVersion; strip any pre-release metadata only for VersionInfoVersion if needed,
# while AppVersion accepts full semver strings.
& $iscc `
    /Qp `
    "/DAppName=$AppName" `
    "/DAppVersion=$AppVersion" `
    "/DAppExe=$AppExe" `
    "/DAppId=$AppId" `
    "/DAppURL=$AppURL" `
    "/DSourceDir=$source" `
    "/DOutputDir=$out" `
    "/DOutputBaseFilename=$OutputBaseFilename" `
    $iss

if ($LASTEXITCODE -ne 0) {
    throw "ISCC failed with exit code $LASTEXITCODE"
}

$installer = Join-Path $out "$OutputBaseFilename.exe"
if (-not (Test-Path -LiteralPath $installer)) {
    throw "Expected installer was not produced: $installer"
}
Write-Output $installer

#!/usr/bin/env bash
# Invokes scripts/release/make-windows-installer.ps1 from Git Bash on Windows
# to build an Inno Setup installer (.exe) beside the portable .zip.
set -euo pipefail
[[ $# -ge 7 && $# -le 8 ]] || {
    echo "usage: build-windows-installer.sh SOURCE_DIR APP_NAME VERSION APP_EXE APP_ID OUT_DIR OUTPUT_BASE [APP_URL]" >&2
    exit 2
}
script_dir=$(cd "$(dirname -- "$0")" && pwd)
ps1=$(cygpath -w "$script_dir/make-windows-installer.ps1")
source_dir=$(cygpath -w "$1")
app_name=$2
version=$3
app_exe=$4
app_id=$5
out_dir=$(cygpath -w "$6")
output_base=$7
app_url=${8:-https://moonframe.dev}

ps=$(command -v pwsh || command -v powershell.exe)
"$ps" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$ps1" \
    -SourceDir "$source_dir" \
    -AppName "$app_name" \
    -AppVersion "$version" \
    -AppExe "$app_exe" \
    -AppId "$app_id" \
    -OutputDir "$out_dir" \
    -OutputBaseFilename "$output_base" \
    -AppURL "$app_url"

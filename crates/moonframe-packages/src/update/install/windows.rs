//! Windows `.exe` (Inno Setup installer) and `.zip` update staging,
//! Authenticode signer verification, and detached PowerShell install/relaunch.

use {
    super::{Lock, Plan, Staged, ensure, run},
    crate::relaunch::launch_args,
    std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    },
};

/// Result of inspecting a Windows executable's Authenticode signature.
#[derive(Debug, PartialEq, Eq)]
enum SignatureState {
    Signed(String),
    NotSigned,
}

const EXPAND_SCRIPT: &str = r#"
param(
    [Parameter(Mandatory = $true)][string]$ZipPath,
    [Parameter(Mandatory = $true)][string]$DestPath
)
$ErrorActionPreference = 'Stop'
Expand-Archive -LiteralPath $ZipPath -DestinationPath $DestPath -Force
"#;

const SIGNATURE_SCRIPT: &str = r#"
param(
    [Parameter(Mandatory = $true)][string]$TargetPath
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $TargetPath -PathType Leaf)) {
    [Console]::Error.WriteLine("File not found: $TargetPath")
    exit 2
}
$sig = Get-AuthenticodeSignature -LiteralPath $TargetPath
if ($sig.Status -eq 'NotSigned') {
    Write-Output 'UNSIGNED'
    exit 0
}
if ($sig.Status -eq 'Valid' -and $sig.SignerCertificate -and $sig.SignerCertificate.Subject) {
    Write-Output ("SIGNED:" + $sig.SignerCertificate.Subject)
    exit 0
}
[Console]::Error.WriteLine("Authenticode status: $($sig.Status)")
exit 3
"#;

pub(super) fn stage(
    file: &Path,
    asset_name: &str,
    work: &Path,
    root: &Path,
    exe: &str,
) -> Result<Staged, String> {
    let running_exe = root.join(exe);
    if asset_name.to_ascii_lowercase().ends_with(".exe") {
        verify_signature(&running_exe, file, work)?;
        let cache = ensure(crate::paths::cache().join("updates"))?;
        let lock = Lock::take_in(&cache, &format!(".{exe}.updating"), root)?;
        let installer = lock.path().join(asset_name);
        fs::copy(file, &installer)
            .map_err(|error| format!("cannot stage {}: {error}", installer.display()))?;
        return Ok(Staged {
            plan: Plan::WindowsInstaller {
                installer,
                root: root.to_owned(),
                exe: exe.to_owned(),
            },
            lock,
        });
    }

    let lock = Lock::take_in(root, &format!(".{exe}.updating"), root)?;
    let unpacked = work.join("unpacked");
    fs::create_dir_all(&unpacked)
        .map_err(|error| format!("cannot create {}: {error}", unpacked.display()))?;
    let expand_script = work.join("expand.ps1");
    fs::write(&expand_script, EXPAND_SCRIPT)
        .map_err(|error| format!("cannot write {}: {error}", expand_script.display()))?;
    let mut cmd = powershell_file(&expand_script);
    cmd.arg("-ZipPath")
        .arg(file)
        .arg("-DestPath")
        .arg(&unpacked);
    run(&mut cmd)?;
    let source =
        find_root(&unpacked, exe).ok_or_else(|| format!("the download does not hold {exe}"))?;
    verify_signature(&running_exe, &source.join(exe), work)?;
    let staged_root = lock.path().join("new");
    copy_dir_all(&source, &staged_root)?;
    Ok(Staged {
        plan: Plan::WindowsZip {
            staged_root,
            root: root.to_owned(),
            exe: exe.to_owned(),
        },
        lock,
    })
}

fn find_root(unpacked: &Path, exe: &str) -> Option<PathBuf> {
    if unpacked.join(exe).is_file() {
        return Some(unpacked.to_owned());
    }
    fs::read_dir(unpacked)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir() && path.join(exe).is_file())
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|error| format!("cannot create {}: {error}", dst.display()))?;
    for entry in fs::read_dir(src)
        .map_err(|error| format!("cannot read {}: {error}", src.display()))?
        .filter_map(Result::ok)
    {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|error| format!("cannot copy {}: {error}", from.display()))?;
        }
    }
    Ok(())
}

/// Inspects the running executable and fails closed: if inspection fails, the
/// update is refused instead of skipping the signer pin. When the running
/// executable is Authenticode-signed, the downloaded executable must carry a
/// valid signature from the exact same signer subject.
fn verify_signature(running: &Path, candidate: &Path, work: &Path) -> Result<(), String> {
    let script = work.join("signature.ps1");
    fs::write(&script, SIGNATURE_SCRIPT)
        .map_err(|error| format!("cannot write {}: {error}", script.display()))?;
    match inspect_signature(running, &script)? {
        SignatureState::Signed(expected) => match inspect_signature(candidate, &script)? {
            SignatureState::Signed(actual) if actual == expected => Ok(()),
            SignatureState::Signed(actual) => Err(format!(
                "the download is signed by {actual}, not {expected}"
            )),
            SignatureState::NotSigned => {
                Err("the download is unsigned, but the running app is signed".to_owned())
            },
        },
        SignatureState::NotSigned => {
            tracing::warn!(
                "{} has no Authenticode signature: relying on SHA256SUMS",
                running.display()
            );
            Ok(())
        },
    }
}

fn inspect_signature(path: &Path, script: &Path) -> Result<SignatureState, String> {
    let mut cmd = powershell_file(script);
    cmd.arg("-TargetPath").arg(path);
    let output = cmd
        .output()
        .map_err(|error| format!("cannot inspect signature of {}: {error}", path.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .unwrap_or("signature inspection failed")
            .trim();
        return Err(format!(
            "cannot verify signature of {}: {detail}",
            path.display()
        ));
    }
    parse_signature_output(&String::from_utf8_lossy(&output.stdout))
}

fn parse_signature_output(stdout: &str) -> Result<SignatureState, String> {
    let line = stdout.trim();
    if line == "UNSIGNED" {
        return Ok(SignatureState::NotSigned);
    }
    if let Some(subject) = line.strip_prefix("SIGNED:") {
        let subject = subject.trim();
        if !subject.is_empty() {
            return Ok(SignatureState::Signed(subject.to_owned()));
        }
    }
    Err(format!("unexpected signature probe output: {line:?}"))
}

const INSTALLER_HELPER: &str = r#"
param(
    [int]$PidToWait,
    [string]$Installer,
    [string]$Root,
    [string]$Exe,
    [string]$Lock,
    [Parameter(ValueFromRemainingArguments=$true)][string[]]$AppArgs
)
$ErrorActionPreference = 'Stop'

function Format-WinArg([string]$Value) {
    if ($null -eq $Value) { return '""' }
    if ($Value -eq '') { return '""' }
    if ($Value -notmatch '[\s"]') { return $Value }
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

try { Wait-Process -Id $PidToWait -ErrorAction SilentlyContinue } catch {}
try {
    $dir = $Root.TrimEnd('\')
    $installerArgs = @(
        '/VERYSILENT',
        '/SUPPRESSMSGBOXES',
        '/NORESTART',
        '/CLOSEAPPLICATIONS',
        (Format-WinArg "/DIR=$dir")
    ) -join ' '
    $null = Start-Process -FilePath $Installer -ArgumentList $installerArgs -Wait -PassThru
    $target = Join-Path $Root $Exe
    if (Test-Path -LiteralPath $target) {
        if ($AppArgs -and $AppArgs.Count -gt 0) {
            $argLine = ($AppArgs | ForEach-Object { Format-WinArg $_ }) -join ' '
            Start-Process -FilePath $target -ArgumentList $argLine
        } else {
            Start-Process -FilePath $target
        }
    }
} finally {
    Remove-Item -LiteralPath $Lock -Recurse -Force -ErrorAction SilentlyContinue
}
"#;

const ZIP_HELPER: &str = r#"
param(
    [int]$PidToWait,
    [string]$Staged,
    [string]$Root,
    [string]$Exe,
    [string]$Lock,
    [Parameter(ValueFromRemainingArguments=$true)][string[]]$AppArgs
)
$ErrorActionPreference = 'Stop'

function Format-WinArg([string]$Value) {
    if ($null -eq $Value) { return '""' }
    if ($Value -eq '') { return '""' }
    if ($Value -notmatch '[\s"]') { return $Value }
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

try { Wait-Process -Id $PidToWait -ErrorAction SilentlyContinue } catch {}
$old = Join-Path $Lock 'old'
New-Item -ItemType Directory -Path $old -Force -ErrorAction Stop | Out-Null
$targetExe = Join-Path $Root $Exe
$swapped = $false
$restored = $false
try {
    Move-Item -LiteralPath $targetExe -Destination (Join-Path $old $Exe) -Force -ErrorAction Stop
    foreach ($sub in @('app', 'bundle', 'plugins', 'toolbox')) {
        $src = Join-Path $Staged $sub
        if (Test-Path -LiteralPath $src) {
            $dst = Join-Path $Root $sub
            if (Test-Path -LiteralPath $dst) {
                Move-Item -LiteralPath $dst -Destination (Join-Path $old $sub) -Force -ErrorAction Stop
            }
            Move-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop
        }
    }
    Move-Item -LiteralPath (Join-Path $Staged $Exe) -Destination $targetExe -Force -ErrorAction Stop
    $swapped = $true
} catch {
    $allRestored = $true
    foreach ($sub in @('app', 'bundle', 'plugins', 'toolbox')) {
        $bak = Join-Path $old $sub
        if (Test-Path -LiteralPath $bak) {
            try {
                $dst = Join-Path $Root $sub
                if (Test-Path -LiteralPath $dst) {
                    Remove-Item -LiteralPath $dst -Recurse -Force -ErrorAction Stop
                }
                Move-Item -LiteralPath $bak -Destination $dst -Force -ErrorAction Stop
            } catch {
                $allRestored = $false
            }
        }
    }
    $bakExe = Join-Path $old $Exe
    if (Test-Path -LiteralPath $bakExe) {
        try {
            if (Test-Path -LiteralPath $targetExe) {
                Remove-Item -LiteralPath $targetExe -Force -ErrorAction Stop
            }
            Move-Item -LiteralPath $bakExe -Destination $targetExe -Force -ErrorAction Stop
        } catch {
            $allRestored = $false
        }
    }
    $restored = $allRestored
}
if (Test-Path -LiteralPath $targetExe) {
    if ($AppArgs -and $AppArgs.Count -gt 0) {
        $argLine = ($AppArgs | ForEach-Object { Format-WinArg $_ }) -join ' '
        Start-Process -FilePath $targetExe -ArgumentList $argLine
    } else {
        Start-Process -FilePath $targetExe
    }
}
if ($swapped -or $restored) {
    Remove-Item -LiteralPath $Lock -Recurse -Force -ErrorAction SilentlyContinue
}
"#;

pub(super) fn relaunch_installer(
    installer: &Path,
    root: &Path,
    exe: &str,
    lock: Lock,
) -> Result<(), String> {
    spawn_ps_helper(INSTALLER_HELPER, installer, root, exe, lock)
}

pub(super) fn relaunch_zip(
    staged_root: &Path,
    root: &Path,
    exe: &str,
    lock: Lock,
) -> Result<(), String> {
    spawn_ps_helper(ZIP_HELPER, staged_root, root, exe, lock)
}

fn spawn_ps_helper(
    script_body: &str,
    payload: &Path,
    root: &Path,
    exe: &str,
    lock: Lock,
) -> Result<(), String> {
    let script = lock.path().join("update.ps1");
    fs::write(&script, script_body)
        .map_err(|error| format!("cannot write {}: {error}", script.display()))?;
    let mut cmd = helper_command(
        &script,
        std::process::id(),
        payload,
        root,
        exe,
        lock.path(),
        &launch_args(),
    );
    let spawned = cmd
        .spawn()
        .map_err(|error| format!("cannot start the installer: {error}"))?;
    drop(spawned);
    lock.release_to_helper();
    Ok(())
}

fn helper_command(
    script: &Path,
    pid: u32,
    payload: &Path,
    root: &Path,
    exe: &str,
    lock: &Path,
    args: &[std::ffi::OsString],
) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(script)
    .arg(pid.to_string())
    .arg(payload)
    .arg(root)
    .arg(exe)
    .arg(lock)
    .args(args)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    cmd
}

fn powershell_file(script: &Path) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(script);
    cmd
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn signature_output_distinguishes_signed_unsigned_and_errors() {
        assert_eq!(
            parse_signature_output("SIGNED:CN=Fabien Penso, O=Moonframe\r\n"),
            Ok(SignatureState::Signed(
                "CN=Fabien Penso, O=Moonframe".to_owned()
            ))
        );
        assert_eq!(
            parse_signature_output("UNSIGNED\r\n"),
            Ok(SignatureState::NotSigned)
        );
        assert!(parse_signature_output("").is_err());
        assert!(parse_signature_output("SIGNED:").is_err());
        assert!(parse_signature_output("HashMismatch").is_err());
    }

    #[test]
    fn windows_helpers_stop_on_errors_quote_args_and_keep_failed_backups() {
        for script in [INSTALLER_HELPER, ZIP_HELPER] {
            assert!(script.contains("$ErrorActionPreference = 'Stop'"));
            assert!(script.contains("function Format-WinArg"));
        }
        assert!(INSTALLER_HELPER.contains("Format-WinArg \"/DIR=$dir\""));
        assert!(ZIP_HELPER.contains("if ($swapped -or $restored)"));
        assert!(ZIP_HELPER.contains("@('app', 'bundle', 'plugins', 'toolbox')"));

        let cmd = helper_command(
            Path::new("C:\\lock\\update.ps1"),
            42,
            Path::new("C:\\lock\\setup.exe"),
            Path::new("C:\\Users\\Jane Doe\\App"),
            "app.exe",
            Path::new("C:\\lock"),
            &["--user".into(), "C:\\Users\\Jane Doe\\cfg".into()],
        );
        let argv: Vec<String> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let file_pos = argv.iter().position(|arg| arg == "-File").expect("-File");
        let hidden_pos = argv
            .iter()
            .position(|arg| arg == "-WindowStyle")
            .expect("-WindowStyle");
        assert!(hidden_pos < file_pos, "-WindowStyle must precede -File");
        assert_eq!(argv[file_pos + 1], "C:\\lock\\update.ps1");
        assert_eq!(argv[file_pos + 2], "42");
    }
}

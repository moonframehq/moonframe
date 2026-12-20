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

pub(super) fn stage(
    file: &Path,
    asset_name: &str,
    work: &Path,
    root: &Path,
    exe: &str,
) -> Result<Staged, String> {
    let running_exe = root.join(exe);
    if asset_name.to_ascii_lowercase().ends_with(".exe") {
        verify_signature(&running_exe, file)?;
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
    run(&mut powershell(&[
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Expand-Archive -LiteralPath $args[0] -DestinationPath $args[1] -Force",
        "--",
        &file.to_string_lossy(),
        &unpacked.to_string_lossy(),
    ]))?;
    let source =
        find_root(&unpacked, exe).ok_or_else(|| format!("the download does not hold {exe}"))?;
    verify_signature(&running_exe, &source.join(exe))?;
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

/// If the running executable carries a valid Authenticode signature, require
/// the downloaded executable to carry a valid signature from the exact same
/// signer subject. Unsigned dev/local builds rely on `SHA256SUMS`.
fn verify_signature(running: &Path, candidate: &Path) -> Result<(), String> {
    let Some(expected) = signer_subject(running) else {
        tracing::warn!(
            "{} has no Authenticode signature: the update is not held to its signer",
            running.display()
        );
        return Ok(());
    };
    let Some(actual) = signer_subject(candidate) else {
        return Err("the download's Authenticode signature is missing or invalid".to_owned());
    };
    if actual != expected {
        return Err(format!(
            "the download is signed by {actual}, not {expected}"
        ));
    }
    Ok(())
}

fn signer_subject(path: &Path) -> Option<String> {
    let output = powershell(&[
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$s = Get-AuthenticodeSignature -LiteralPath $args[0]; \
         if ($s.Status -eq 'Valid' -and $s.SignerCertificate) { $s.SignerCertificate.Subject }",
        "--",
        &path.to_string_lossy(),
    ])
    .output()
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let subject = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!subject.is_empty()).then_some(subject)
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
try { Wait-Process -Id $PidToWait -ErrorAction SilentlyContinue } catch {}
$p = Start-Process -FilePath $Installer -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CLOSEAPPLICATIONS', "/DIR=$Root"
) -Wait -PassThru
$target = Join-Path $Root $Exe
if (Test-Path -LiteralPath $target) {
    if ($AppArgs -and $AppArgs.Count -gt 0) {
        Start-Process -FilePath $target -ArgumentList $AppArgs
    } else {
        Start-Process -FilePath $target
    }
}
Remove-Item -LiteralPath $Lock -Recurse -Force -ErrorAction SilentlyContinue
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
try { Wait-Process -Id $PidToWait -ErrorAction SilentlyContinue } catch {}
$old = Join-Path $Lock 'old'
New-Item -ItemType Directory -Path $old -Force | Out-Null
$targetExe = Join-Path $Root $Exe
$swapped = $false
try {
    Move-Item -LiteralPath $targetExe -Destination (Join-Path $old $Exe) -Force
    foreach ($sub in @('app', 'bundle', 'toolbox')) {
        $src = Join-Path $Staged $sub
        if (Test-Path -LiteralPath $src) {
            $dst = Join-Path $Root $sub
            if (Test-Path -LiteralPath $dst) {
                Move-Item -LiteralPath $dst -Destination (Join-Path $old $sub) -Force
            }
            Move-Item -LiteralPath $src -Destination $dst -Force
        }
    }
    Move-Item -LiteralPath (Join-Path $Staged $Exe) -Destination $targetExe -Force
    $swapped = $true
} catch {
    foreach ($sub in @('app', 'bundle', 'toolbox')) {
        $bak = Join-Path $old $sub
        if (Test-Path -LiteralPath $bak) {
            $dst = Join-Path $Root $sub
            Remove-Item -LiteralPath $dst -Recurse -Force -ErrorAction SilentlyContinue
            Move-Item -LiteralPath $bak -Destination $dst -Force
        }
    }
    $bakExe = Join-Path $old $Exe
    if (Test-Path -LiteralPath $bakExe) {
        Move-Item -LiteralPath $bakExe -Destination $targetExe -Force
    }
}
if (Test-Path -LiteralPath $targetExe) {
    if ($AppArgs -and $AppArgs.Count -gt 0) {
        Start-Process -FilePath $targetExe -ArgumentList $AppArgs
    } else {
        Start-Process -FilePath $targetExe
    }
}
Remove-Item -LiteralPath $Lock -Recurse -Force -ErrorAction SilentlyContinue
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
    .arg(&script)
    .arg(std::process::id().to_string())
    .arg(payload)
    .arg(root)
    .arg(exe)
    .arg(lock.path())
    .args(launch_args())
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    let spawned = cmd
        .spawn()
        .map_err(|error| format!("cannot start the installer: {error}"))?;
    drop(spawned);
    lock.release_to_helper();
    Ok(())
}

fn powershell(args: &[&str]) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(args);
    cmd
}

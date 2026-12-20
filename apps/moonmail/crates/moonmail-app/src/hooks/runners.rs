//! Pluggable [`HookRunner`] implementations with zero hard external crate
//! dependencies: detects installed binaries (`opencode`, `claude`, `codex`,
//! optional `herdr-acp`, optional `tmux`, or a user `command`) at runtime.
#[cfg(feature = "hook-runner-tmux")]
use super::shell_quote;
use {
    super::{HookInvocation, HookOutcome, HookRunner, token_env_name},
    serde::Serialize,
    std::{
        io::{Read, Write},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::{Duration, Instant},
    },
};

#[derive(Debug)]
pub enum RunnerError {
    Unavailable(String),
    Spawn {
        runner: &'static str,
        source: std::io::Error,
    },
    Timeout {
        runner: &'static str,
        secs: u64,
    },
    ExitFailure {
        runner: &'static str,
        status: String,
        detail: String,
    },
    Io(std::io::Error),
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(name) => write!(f, "Runner `{name}` is not installed or unavailable"),
            Self::Spawn { runner, source } => {
                write!(f, "Runner `{runner}` failed to start: {source}")
            },
            Self::Timeout { runner, secs } => {
                write!(f, "Runner `{runner}` timed out after {secs}s")
            },
            Self::ExitFailure {
                runner,
                status,
                detail,
            } => write!(f, "Runner `{runner}` exited with {status}: {detail}"),
            Self::Io(err) => write!(f, "Runner I/O error: {err}"),
        }
    }
}

impl std::error::Error for RunnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn { source, .. } | Self::Io(source) => Some(source),
            _ => None,
        }
    }
}

impl From<std::io::Error> for RunnerError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RunnerInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub available: bool,
}

/// Static-dispatch wrapper over built-in runners.
#[derive(Clone, Debug)]
pub enum BuiltinRunner {
    OpenCode(OpenCodeRunner),
    Claude(ClaudeRunner),
    Codex(CodexRunner),
    #[cfg(feature = "hook-runner-herdr")]
    Herdr(HerdrRunner),
    #[cfg(feature = "hook-runner-tmux")]
    Tmux(TmuxRunner),
    Command(CommandRunner),
}

impl HookRunner for BuiltinRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        match self {
            Self::OpenCode(r) => r.id(),
            Self::Claude(r) => r.id(),
            Self::Codex(r) => r.id(),
            #[cfg(feature = "hook-runner-herdr")]
            Self::Herdr(r) => r.id(),
            #[cfg(feature = "hook-runner-tmux")]
            Self::Tmux(r) => r.id(),
            Self::Command(r) => r.id(),
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::OpenCode(r) => r.label(),
            Self::Claude(r) => r.label(),
            Self::Codex(r) => r.label(),
            #[cfg(feature = "hook-runner-herdr")]
            Self::Herdr(r) => r.label(),
            #[cfg(feature = "hook-runner-tmux")]
            Self::Tmux(r) => r.label(),
            Self::Command(r) => r.label(),
        }
    }

    fn available(&self) -> bool {
        match self {
            Self::OpenCode(r) => r.available(),
            Self::Claude(r) => r.available(),
            Self::Codex(r) => r.available(),
            #[cfg(feature = "hook-runner-herdr")]
            Self::Herdr(r) => r.available(),
            #[cfg(feature = "hook-runner-tmux")]
            Self::Tmux(r) => r.available(),
            Self::Command(r) => r.available(),
        }
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        match self {
            Self::OpenCode(r) => r.run(invocation),
            Self::Claude(r) => r.run(invocation),
            Self::Codex(r) => r.run(invocation),
            #[cfg(feature = "hook-runner-herdr")]
            Self::Herdr(r) => r.run(invocation),
            #[cfg(feature = "hook-runner-tmux")]
            Self::Tmux(r) => r.run(invocation),
            Self::Command(r) => r.run(invocation),
        }
    }
}

/// List every compiled runner and whether its binary is present on this machine.
pub fn available_runners() -> Vec<RunnerInfo> {
    let mut runners = vec![
        info(&OpenCodeRunner),
        info(&ClaudeRunner),
        info(&CodexRunner),
    ];
    #[cfg(feature = "hook-runner-herdr")]
    runners.push(info(&HerdrRunner));
    #[cfg(feature = "hook-runner-tmux")]
    runners.push(info(&TmuxRunner));
    runners.push(info(&CommandRunner));
    let any_auto = runners.iter().any(|r| r.id != "command" && r.available);
    let mut out = vec![RunnerInfo {
        id: "auto",
        label: "Auto (first available)",
        available: any_auto,
    }];
    out.extend(runners);
    out
}

fn info<R: HookRunner>(runner: &R) -> RunnerInfo {
    RunnerInfo {
        id: runner.id(),
        label: runner.label(),
        available: runner.available(),
    }
}

/// Resolve a hook's configured `runner` (`auto` picks the first installed CLI).
pub fn resolve_runner(requested: &str) -> Result<BuiltinRunner, RunnerError> {
    match requested {
        "opencode" => {
            let runner = OpenCodeRunner;
            if runner.available() {
                Ok(BuiltinRunner::OpenCode(runner))
            } else {
                Err(RunnerError::Unavailable("opencode".into()))
            }
        },
        "claude" => {
            let runner = ClaudeRunner;
            if runner.available() {
                Ok(BuiltinRunner::Claude(runner))
            } else {
                Err(RunnerError::Unavailable("claude".into()))
            }
        },
        "codex" => {
            let runner = CodexRunner;
            if runner.available() {
                Ok(BuiltinRunner::Codex(runner))
            } else {
                Err(RunnerError::Unavailable("codex".into()))
            }
        },
        #[cfg(feature = "hook-runner-herdr")]
        "herdr" => {
            let runner = HerdrRunner;
            if runner.available() {
                Ok(BuiltinRunner::Herdr(runner))
            } else {
                Err(RunnerError::Unavailable("herdr-acp".into()))
            }
        },
        #[cfg(feature = "hook-runner-tmux")]
        "tmux" => {
            let runner = TmuxRunner;
            if runner.available() {
                Ok(BuiltinRunner::Tmux(runner))
            } else {
                Err(RunnerError::Unavailable("tmux".into()))
            }
        },
        "command" => Ok(BuiltinRunner::Command(CommandRunner)),
        "auto" => {
            if OpenCodeRunner.available() {
                return Ok(BuiltinRunner::OpenCode(OpenCodeRunner));
            }
            if ClaudeRunner.available() {
                return Ok(BuiltinRunner::Claude(ClaudeRunner));
            }
            if CodexRunner.available() {
                return Ok(BuiltinRunner::Codex(CodexRunner));
            }
            #[cfg(feature = "hook-runner-herdr")]
            if HerdrRunner.available() {
                return Ok(BuiltinRunner::Herdr(HerdrRunner));
            }
            #[cfg(feature = "hook-runner-tmux")]
            if TmuxRunner.available() {
                return Ok(BuiltinRunner::Tmux(TmuxRunner));
            }
            Err(RunnerError::Unavailable(
                "auto (install opencode, claude, codex, herdr-acp, or configure a custom command)"
                    .into(),
            ))
        },
        other => Err(RunnerError::Unavailable(other.into())),
    }
}

/// Locate an executable on `PATH` or common macOS/Homebrew install locations.
pub fn find_binary(name: &str, extra_paths: &[&str]) -> Option<PathBuf> {
    if name.contains(std::path::MAIN_SEPARATOR) {
        let candidate = PathBuf::from(name);
        return is_executable(&candidate).then_some(candidate);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        let candidate = Path::new(dir).join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    for path in extra_paths {
        let candidate = PathBuf::from(path);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Spawn `command`, optionally feed `stdin_bytes`, and wait up to `timeout`,
/// killing the child cleanly if the timeout expires.
fn run_with_timeout(
    runner: &'static str,
    mut command: Command,
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
) -> Result<String, RunnerError> {
    command
        .stdin(if stdin_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|source| RunnerError::Spawn { runner, source })?;
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(bytes);
    }
    let stdout_handle = child.stdout.take().map(spawn_drain);
    let stderr_handle = child.stderr.take().map(spawn_drain);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunnerError::Timeout {
                    runner,
                    secs: timeout.as_secs(),
                });
            },
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if !status.success() {
        let detail = if stderr.trim().is_empty() {
            stdout.trim().chars().take(400).collect()
        } else {
            stderr.trim().chars().take(400).collect()
        };
        return Err(RunnerError::ExitFailure {
            runner,
            status: status.to_string(),
            detail,
        });
    }
    Ok(stdout)
}

fn spawn_drain(pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.take(512 * 1024).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

fn parse_json_outcome(stdout: &str) -> HookOutcome {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return HookOutcome::default();
    }
    let mut session_id = None;
    let mut last_text = None;
    // Handle either a single JSON document or newline-delimited JSON events.
    for line in trimmed.lines() {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
            if let Some(sid) = value
                .get("session_id")
                .or_else(|| value.get("sessionID"))
                .and_then(serde_json::Value::as_str)
                && !sid.is_empty()
            {
                session_id = Some(sid.to_owned());
            }
            if let Some(text) = value
                .get("result")
                .or_else(|| value.get("text"))
                .or_else(|| value.pointer("/part/text"))
                .and_then(serde_json::Value::as_str)
                && !text.trim().is_empty()
            {
                last_text = Some(text.trim().to_owned());
            }
        }
    }
    let summary = last_text.or_else(|| Some(trimmed.chars().take(1000).collect()));
    HookOutcome {
        summary,
        session_id,
    }
}

fn apply_common_env(cmd: &mut Command, invocation: &HookInvocation) {
    cmd.current_dir(&invocation.workspace_dir)
        .env(token_env_name(), invocation.token_wire())
        .env("MOONMAIL_BIN", &invocation.moonmail_bin)
        .env("MOONMAIL_RUN_ID", invocation.run_id.to_string());
}

#[derive(Clone, Debug, Default)]
pub struct OpenCodeRunner;

impl HookRunner for OpenCodeRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "opencode"
    }

    fn label(&self) -> &'static str {
        "OpenCode"
    }

    fn available(&self) -> bool {
        find_binary("opencode", &[]).is_some()
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let bin = find_binary("opencode", &[])
            .ok_or_else(|| RunnerError::Unavailable("opencode".into()))?;
        let mut cmd = Command::new(bin);
        cmd.args(["run", "--format", "json"]);
        if !invocation.hook.model.is_empty() {
            cmd.args(["--model", &invocation.hook.model]);
        }
        cmd.arg(&invocation.prompt);
        apply_common_env(&mut cmd, invocation);
        let stdout = run_with_timeout("opencode", cmd, None, invocation.timeout)?;
        Ok(parse_json_outcome(&stdout))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClaudeRunner;

impl HookRunner for ClaudeRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "claude"
    }

    fn label(&self) -> &'static str {
        "Claude Code"
    }

    fn available(&self) -> bool {
        find_binary("claude", &[]).is_some()
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let bin =
            find_binary("claude", &[]).ok_or_else(|| RunnerError::Unavailable("claude".into()))?;
        let allowed = invocation
            .allowed_mcp_tools
            .iter()
            .map(|name| format!("mcp__moonmail__{name}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut cmd = Command::new(bin);
        cmd.args([
            "-p",
            &invocation.prompt,
            "--output-format",
            "json",
            "--mcp-config",
            ".mcp.json",
            "--strict-mcp-config",
            "--permission-mode",
            "bypassPermissions",
            "--allowedTools",
            &allowed,
        ]);
        if !invocation.hook.model.is_empty() {
            cmd.args(["--model", &invocation.hook.model]);
        }
        apply_common_env(&mut cmd, invocation);
        let stdout = run_with_timeout("claude", cmd, None, invocation.timeout)?;
        Ok(parse_json_outcome(&stdout))
    }
}

#[derive(Clone, Debug, Default)]
pub struct CodexRunner;

impl HookRunner for CodexRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "codex"
    }

    fn label(&self) -> &'static str {
        "Codex"
    }

    fn available(&self) -> bool {
        find_binary("codex", &[]).is_some()
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let bin =
            find_binary("codex", &[]).ok_or_else(|| RunnerError::Unavailable("codex".into()))?;
        let mut cmd = Command::new(bin);
        cmd.args(["exec", "--sandbox", "read-only"]);
        if !invocation.hook.model.is_empty() {
            cmd.args(["--model", &invocation.hook.model]);
        }
        cmd.arg(&invocation.prompt);
        apply_common_env(&mut cmd, invocation);
        let stdout = run_with_timeout("codex", cmd, None, invocation.timeout)?;
        Ok(parse_json_outcome(&stdout))
    }
}

#[cfg(feature = "hook-runner-herdr")]
#[derive(Clone, Debug, Default)]
pub struct HerdrRunner;

#[cfg(feature = "hook-runner-herdr")]
impl HerdrRunner {
    fn binary() -> Option<PathBuf> {
        find_binary(
            "herdr-acp",
            &["/Applications/Sheprd.app/Contents/MacOS/herdr-acp"],
        )
    }
}

#[cfg(feature = "hook-runner-herdr")]
impl HookRunner for HerdrRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "herdr"
    }

    fn label(&self) -> &'static str {
        "Herdr ACP"
    }

    fn available(&self) -> bool {
        Self::binary().is_some()
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let bin = Self::binary().ok_or_else(|| RunnerError::Unavailable("herdr-acp".into()))?;
        let mut cmd = Command::new(bin);
        cmd.args(["run", "--cwd"]);
        cmd.arg(&invocation.workspace_dir);
        if !invocation.hook.model.is_empty() {
            cmd.args(["--model", &invocation.hook.model]);
        }
        cmd.arg(&invocation.prompt);
        apply_common_env(&mut cmd, invocation);
        let stdout = run_with_timeout("herdr", cmd, None, invocation.timeout)?;
        Ok(parse_json_outcome(&stdout))
    }
}

#[cfg(feature = "hook-runner-tmux")]
#[derive(Clone, Debug, Default)]
pub struct TmuxRunner;

#[cfg(feature = "hook-runner-tmux")]
impl TmuxRunner {
    fn inner_command(invocation: &HookInvocation) -> Result<String, RunnerError> {
        let prompt_file = invocation.workspace_dir.join("prompt.txt");
        let prompt_q = shell_quote(&prompt_file.display().to_string());
        if !invocation.hook.command.trim().is_empty() {
            return Ok(invocation.hook.command.trim().to_owned());
        }
        if let Some(bin) = find_binary("opencode", &[]) {
            let mut cmd = format!(
                "{} run --format json",
                shell_quote(&bin.display().to_string())
            );
            if !invocation.hook.model.is_empty() {
                cmd.push_str(&format!(" --model {}", shell_quote(&invocation.hook.model)));
            }
            cmd.push_str(&format!(" \"$(cat {prompt_q})\""));
            return Ok(cmd);
        }
        if let Some(bin) = find_binary("claude", &[]) {
            let allowed = invocation
                .allowed_mcp_tools
                .iter()
                .map(|name| format!("mcp__moonmail__{name}"))
                .collect::<Vec<_>>()
                .join(",");
            let mut cmd = format!(
                "{} -p \"$(cat {prompt_q})\" --output-format json --mcp-config .mcp.json --strict-mcp-config --permission-mode bypassPermissions --allowedTools {}",
                shell_quote(&bin.display().to_string()),
                shell_quote(&allowed),
            );
            if !invocation.hook.model.is_empty() {
                cmd.push_str(&format!(" --model {}", shell_quote(&invocation.hook.model)));
            }
            return Ok(cmd);
        }
        if let Some(bin) = find_binary("codex", &[]) {
            let mut cmd = format!(
                "{} exec --sandbox read-only",
                shell_quote(&bin.display().to_string())
            );
            if !invocation.hook.model.is_empty() {
                cmd.push_str(&format!(" --model {}", shell_quote(&invocation.hook.model)));
            }
            cmd.push_str(&format!(" \"$(cat {prompt_q})\""));
            return Ok(cmd);
        }
        Err(RunnerError::Unavailable(
            "tmux (no inner agent CLI found; install opencode, claude, codex, or set hook command)"
                .into(),
        ))
    }
}

#[cfg(feature = "hook-runner-tmux")]
impl HookRunner for TmuxRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "tmux"
    }

    fn label(&self) -> &'static str {
        "tmux session"
    }

    fn available(&self) -> bool {
        find_binary("tmux", &[]).is_some()
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let tmux =
            find_binary("tmux", &[]).ok_or_else(|| RunnerError::Unavailable("tmux".into()))?;
        let inner = Self::inner_command(invocation)?;
        let out_file = invocation.workspace_dir.join("tmux-stdout.txt");
        let code_file = invocation.workspace_dir.join("tmux-exit.txt");
        let event_file = invocation.workspace_dir.join("event.json");
        std::fs::write(&event_file, &invocation.event_json)?;
        let env_file = invocation.workspace_dir.join("tmux-env.sh");
        let env_body = format!(
            "export {}={}\nexport MOONMAIL_BIN={}\nexport MOONMAIL_RUN_ID={}\n",
            token_env_name(),
            shell_quote(invocation.token_wire()),
            shell_quote(&invocation.moonmail_bin.display().to_string()),
            invocation.run_id,
        );
        std::fs::write(&env_file, env_body)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o600))?;
        }
        let run_script = invocation.workspace_dir.join("tmux-run.sh");
        let script = format!(
            "#!/bin/sh\n. {}\ncd {} || exit 1\n{inner} < {} > {} 2>&1\ncode=$?\nprintf '%s' \"$code\" > {}\nexit \"$code\"\n",
            shell_quote(&env_file.display().to_string()),
            shell_quote(&invocation.workspace_dir.display().to_string()),
            shell_quote(&event_file.display().to_string()),
            shell_quote(&out_file.display().to_string()),
            shell_quote(&code_file.display().to_string()),
        );
        std::fs::write(&run_script, script)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&run_script, std::fs::Permissions::from_mode(0o700))?;
        }
        let session = format!("moonmail-hook-{}", invocation.run_id);
        let mut launch = Command::new(&tmux);
        launch.args(["new-session", "-d", "-s", &session]);
        launch.arg(&run_script);
        let status = launch.status().map_err(|source| RunnerError::Spawn {
            runner: "tmux",
            source,
        })?;
        if !status.success() {
            return Err(RunnerError::ExitFailure {
                runner: "tmux",
                status: status.to_string(),
                detail: "Could not start detached tmux session".into(),
            });
        }
        let deadline = Instant::now() + invocation.timeout;
        while !code_file.exists() {
            if Instant::now() >= deadline {
                let _ = Command::new(&tmux)
                    .args(["kill-session", "-t", &session])
                    .status();
                return Err(RunnerError::Timeout {
                    runner: "tmux",
                    secs: invocation.timeout.as_secs(),
                });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = Command::new(&tmux)
            .args(["kill-session", "-t", &session])
            .status();
        let code = std::fs::read_to_string(&code_file)
            .unwrap_or_default()
            .trim()
            .parse::<i32>()
            .unwrap_or(1);
        let stdout = std::fs::read_to_string(&out_file).unwrap_or_default();
        if code != 0 {
            return Err(RunnerError::ExitFailure {
                runner: "tmux",
                status: format!("exit status {code}"),
                detail: stdout.trim().chars().take(400).collect(),
            });
        }
        Ok(parse_json_outcome(&stdout))
    }
}

#[derive(Clone, Debug, Default)]
pub struct CommandRunner;

impl HookRunner for CommandRunner {
    type Error = RunnerError;

    fn id(&self) -> &'static str {
        "command"
    }

    fn label(&self) -> &'static str {
        "Custom command"
    }

    fn available(&self) -> bool {
        true
    }

    fn run(&self, invocation: &HookInvocation) -> Result<HookOutcome, RunnerError> {
        let program = invocation.hook.command.trim();
        if program.is_empty() {
            return Err(RunnerError::Unavailable(
                "command (set executable path)".into(),
            ));
        }
        let mut cmd = if cfg!(unix) {
            let mut sh = Command::new("/bin/sh");
            sh.args(["-c", program]);
            sh
        } else {
            Command::new(program)
        };
        apply_common_env(&mut cmd, invocation);
        cmd.env("MOONMAIL_EVENT_JSON", &invocation.event_json);
        let stdout = run_with_timeout(
            "command",
            cmd,
            Some(invocation.event_json.as_bytes()),
            invocation.timeout,
        )?;
        Ok(parse_json_outcome(&stdout))
    }
}

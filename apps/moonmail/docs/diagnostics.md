# Moonmail Diagnostics, Redacted Logs, Crash Reports & Hang Watchdog

Moonmail writes local, PII-redacted diagnostic logs, crash reports, and hang
reports so desktop issues can be diagnosed without leaking mail contents,
account addresses, credentials, or local usernames. Nothing leaves the machine
automatically.

## Where Diagnostic Files Live

Moonmail resolves a portable logs directory per OS and profile:

| Platform | Normal profile | Demo (`MOONMAIL_DEMO=1`) | Read-only build |
| --- | --- | --- | --- |
| macOS | `~/Library/Logs/Moonmail/` | `~/Library/Logs/Moonmail-Demo/` | `~/Library/Logs/Moonmail-ReadOnly/` |
| Linux / Unix | `$XDG_STATE_HOME/moonmail/logs/` (fallback `~/.local/state/moonmail/logs/`) | `.../moonmail-demo/logs/` | `.../moonmail-read-only/logs/` |
| Windows | `%LOCALAPPDATA%\Moonmail\logs\` (fallback `%USERPROFILE%\AppData\Local\Moonmail\logs\`) | `...\Moonmail-Demo\logs\` | `...\Moonmail-ReadOnly\logs\` |

Overrides:
- `MOONMAIL_LOGS_DIR=/path/to/logs` — explicitly overrides the logs directory.
- `MOONMAIL_DATA_DIR=/path/to/archive` — places logs at `$MOONMAIL_DATA_DIR/logs`
  when `MOONMAIL_LOGS_DIR` is not set.
- Isolated validation runs (`--check`, `mockup`, `bundle`) write into their
  temporary directory and never touch your real logs folder.

Files inside the logs directory (created with `0600` permissions on Unix,
including collected bug-report bundles):
- `moonmail.log` (+ `.1`, `.2`, `.3`) — size-rotating logs, **1 MiB per file,
  4 files max (4 MiB hard cap; oversized lines are truncated cleanly on UTF-8
  boundaries)**, written asynchronously on a dedicated `moonmail-log-writer`
  thread over a bounded queue so the UI/window thread never blocks on disk I/O.
- `crash-<YYYYMMDD-HHMMSSZ>-<pid>.txt` — redacted panic reports, retaining the
  **5 newest** reports.
- `crash-noted` — marker recording the newest crash report already logged on
  startup.
- `hang-<YYYYMMDD-HHMMSSZ>-<pid>.txt` — redacted hang reports when the
  provider/UI loop stalls for **5 seconds**, retaining the **5 newest** reports.

## Controlling Log Verbosity

- `MOONMAIL_FILE_LOG` controls what goes into `moonmail.log` (uses standard
  `tracing_subscriber::EnvFilter` syntax).
- If `MOONMAIL_FILE_LOG` is unset, `RUST_LOG` is used.
- Default when neither is set: `info,moonmail=info,moonframe=info`.
- To capture per-click timing breakdowns alongside normal logs:
  ```sh
  RUST_LOG=info,moonmail::perf=debug,moonframe::perf=debug just run
  ```

## Automatic PII & Secret Redaction

Every log line written to `moonmail.log`, every `crash-*.txt`, every
`hang-*.txt`, and every collected bug-report bundle passes through
`diagnostics::redact`:

- **Email addresses & Message-IDs** (`user@domain.tld`, `<addr@host>`,
  `mailto:...`, `user@localhost`) → `[REDACTED_EMAIL]` / `mailto:[REDACTED]`.
- **URLs** (`https://`, `imaps://`, `smtps://`, `caldav://`, etc.) — strips
  `userinfo@`, path, query string, and fragment while keeping
  `scheme://host[:port]` so server hostnames stay actionable. `file://` URLs are
  redacted to `file://[REDACTED]`.
- **Credentials & tokens** — strips `Authorization`, `Cookie`, `Set-Cookie`,
  `X-Api-Key`, `Bearer`/`Basic`/`XOAUTH2`/`AUTH PLAIN`/`LOGIN` payloads, secret
  key-value pairs (`password`, `secret`, `access_token`, `refresh_token`,
  `client_secret`, `api_key`, etc.), JWTs (`eyJ...`), and known provider token
  prefixes (`ya29.`, `fmu1-`, `ghp_`, `sk-`, etc.).
- **Opaque 32+ character IDs & UUIDs** — strips 32+ character alphanumeric/base64
  IDs, 32+ digit numbers, and UUIDs → `[REDACTED_ID]`.
- **Home directory prefixes** — replaces the user's home path (and standard
  `/Users/<name>`, `/home/<name>`, `C:\Users\<name>` layouts) with `~`.

> **Before sharing a bug report:** Always skim the generated bundle once to
> confirm no free-form error text or custom hostname you wish to keep private
> remains.

## Crash Reports

On GUI startup Moonmail installs a redacted panic hook (`diagnostics::crash`)
that chains to Rust's default hook. On panic it writes:
- Timestamp, Moonmail version, profile (`normal`/`demo`/`read-only`), OS & arch
- Thread name, panic location, redacted panic payload, and captured backtrace
- At most 5 crash reports per run (guarding against panic loops) and at most 5
  files retained on disk.

On the next launch Moonmail checks for any unseen crash report and logs a
warning naming its path so it appears in `moonmail.log`.

## 5-Second Hang Watchdog

Moonmail runs a lightweight background watchdog thread (`moonmail-hang-watch`)
monitoring the `provider:mail` event loop:

- **Active heartbeat (1 s cadence):** While the provider loop is active, it
  records a beat at most once per second (lock-free throttling on the 100 ms
  tick fast path) and enters a lightweight RAII `WorkGuard` around `start`,
  `receive`, and `tick`.
- **5-second hang threshold:** If the loop stops making progress for 5 seconds,
  the watchdog writes a redacted `hang-<timestamp>-<pid>.txt` (including the
  last active phase and, on Linux, safe `/proc/self/task` thread states and
  kernel wait channels) and logs an `ERROR` event.
- **Recovery duration:** When the loop unblocks, the watchdog thread appends
  `recovered_at` and `recovered_after_secs` to the hang report and logs a `WARN`
  event with the recovery duration.
- **Zero idle wakeups / zero UI redraws:** All report I/O runs exclusively on
  the watchdog background thread. When disarmed / idle (`set_idle()` with no
  active `WorkGuard`), the watchdog thread parks in `Condvar::wait` with no
  timeout, adding zero wakeups, zero timers, and zero GPUI frame redraws.

## Collecting a Redacted Bug-Report Bundle

You can inspect diagnostics status or generate a single self-contained,
re-redacted bug-report bundle even while Moonmail is open (or hung):

```sh
# Print redacted diagnostics summary (logs folder, file sizes, crash/hang counts):
cargo run --locked -p moonmail-app -- diagnostics

# Collect a redacted bug-report bundle (summary + latest crash + latest hang + recent log tail):
cargo run --locked -p moonmail-app -- diagnostics --bundle /tmp/moonmail-bug-report.txt
```

Attach `/tmp/moonmail-bug-report.txt` (after a quick visual check) when filing
an issue.

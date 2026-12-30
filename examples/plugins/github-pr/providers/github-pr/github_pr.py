#!/usr/bin/env python3
"""On-demand GitHub PR and CI provider backed by the `gh` CLI.

Protocol (JSON Lines on stdin/stdout):
- Accepts only messages from `OWNER` ("github-pr"):
  - {"inspect": "<worktree_path>", "force": false}
  - {"clear": true}
  - {"merge": {"path": "<worktree_path>", "number": 123, "method": "squash", "head_oid": "..."}}
- Publishes one JSON object per line matching `types.luau`'s `Published`.
- Stays completely quiet when idle or before a worktree is requested.
- Exits cleanly with code 0 on stdin EOF.
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from typing import Any, Callable

OWNER = "github-pr"
MAX_LINE_BYTES = 16384
MAX_PATH_LEN = 4096
INSPECT_TIMEOUT = 25
MERGE_TIMEOUT = 30
VALID_METHODS = ("squash", "merge", "rebase")
HEX_OID_RE = re.compile(r"^[0-9a-fA-F]{7,64}$")

PR_VIEW_FIELDS = (
    "number,title,url,state,isDraft,baseRefName,headRefName,headRefOid,"
    "mergeable,mergeStateStatus,reviewDecision,additions,deletions,statusCheckRollup"
)
PR_LIST_FIELDS = (
    "number,title,url,isDraft,headRefName,baseRefName,"
    "mergeStateStatus,reviewDecision,statusCheckRollup"
)

CHECK_SORT_ORDER = {
    "failed": 0,
    "pending": 1,
    "passed": 2,
    "skipped": 3,
    "cancelled": 4,
}


def safe_url(value: Any) -> str | None:
    if not isinstance(value, str):
        return None
    if not value.startswith("https://"):
        return None
    if any(ch in value for ch in ("\r", "\n", "\x00", " ")):
        return None
    return value


def find_gh() -> str | None:
    override = os.environ.get("GH_BIN")
    if override is not None:
        if not override:
            return None
        candidate = Path(override)
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
        return None
    return shutil.which("gh")


def validate_worktree_path(raw: Any) -> tuple[Path | None, str | None]:
    if not isinstance(raw, str) or not raw or len(raw) > MAX_PATH_LEN:
        return None, "Invalid worktree path."
    if "\x00" in raw or "\n" in raw or "\r" in raw:
        return None, "Invalid worktree path."
    if not os.path.isabs(raw):
        return None, "Worktree path must be absolute."
    try:
        resolved = Path(raw).resolve(strict=True)
    except OSError:
        return None, "Worktree folder does not exist."
    if not resolved.is_dir():
        return None, "Worktree path is not a folder."
    current = resolved
    while True:
        if (current / ".git").exists():
            return resolved, None
        parent = current.parent
        if parent == current:
            return None, "Folder is not inside a git repository."
        current = parent


def first_line(text: str, limit: int = 240) -> str:
    for line in text.splitlines():
        cleaned = line.strip()
        if cleaned:
            return cleaned[:limit]
    return ""


def classify_gh_error(stderr: str) -> tuple[str, str]:
    lower = stderr.lower()
    if (
        "not logged into" in lower
        or "gh auth login" in lower
        or "authentication" in lower
        or "bad credentials" in lower
        or "http 401" in lower
        or "set the gh_token" in lower
    ):
        return (
            "unauthenticated",
            "GitHub CLI is not signed in. Run `gh auth login` in a terminal.",
        )
    if (
        "none of the git remotes" in lower
        or "no git remotes" in lower
        or "not a git repository" in lower
        or "could not determine base repository" in lower
        or "failed to run git" in lower
    ):
        return "no_repo", "This worktree has no GitHub remote."
    detail = first_line(stderr)
    return "error", detail or "GitHub CLI returned an error."


def is_no_pr_error(stderr: str) -> bool:
    lower = stderr.lower()
    return (
        "no pull requests found for branch" in lower
        or "could not find pull request" in lower
        or "no pull request found" in lower
    )


def normalize_check(item: Any) -> dict[str, Any] | None:
    if not isinstance(item, dict):
        return None
    typename = item.get("__typename")
    if typename == "StatusContext" or ("context" in item and "name" not in item):
        name = str(item.get("context") or "").strip()
        if not name:
            return None
        raw_state = str(item.get("state") or "").upper()
        if raw_state == "SUCCESS":
            state = "passed"
        elif raw_state in ("FAILURE", "ERROR"):
            state = "failed"
        else:
            state = "pending"
        out: dict[str, Any] = {"name": name, "state": state}
        desc = str(item.get("description") or "").strip()
        if desc and state != "passed":
            out["detail"] = desc[:80]
        url = safe_url(item.get("targetUrl"))
        if url:
            out["url"] = url
        return out

    name = str(item.get("name") or "").strip()
    if not name:
        return None
    workflow = str(item.get("workflowName") or "").strip()
    display = f"{workflow} / {name}" if workflow and workflow.lower() not in name.lower() else name
    status = str(item.get("status") or "").upper()
    conclusion = str(item.get("conclusion") or "").upper()
    detail: str | None = None
    if status and status != "COMPLETED":
        state = "pending"
        if status in ("QUEUED", "WAITING", "PENDING"):
            detail = status.lower()
    elif conclusion == "SUCCESS":
        state = "passed"
    elif conclusion == "NEUTRAL":
        state = "passed"
        detail = "neutral"
    elif conclusion == "SKIPPED":
        state = "skipped"
    elif conclusion in ("CANCELLED", "STALE"):
        state = "cancelled"
        if conclusion == "STALE":
            detail = "stale"
    elif conclusion in ("FAILURE", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"):
        state = "failed"
        if conclusion != "FAILURE":
            detail = conclusion.lower().replace("_", " ")
    else:
        state = "pending"
    out = {"name": display, "state": state}
    if detail:
        out["detail"] = detail
    url = safe_url(item.get("detailsUrl"))
    if url:
        out["url"] = url
    return out


def summarize_checks(rollup: Any) -> tuple[list[dict[str, Any]], dict[str, int]]:
    items = rollup if isinstance(rollup, list) else []
    checks: list[dict[str, Any]] = []
    counts = {
        "total": 0,
        "passed": 0,
        "failed": 0,
        "pending": 0,
        "skipped": 0,
        "cancelled": 0,
    }
    for raw in items:
        norm = normalize_check(raw)
        if norm is None:
            continue
        checks.append(norm)
        counts["total"] += 1
        key = norm["state"]
        if key in counts:
            counts[key] += 1
    checks.sort(key=lambda item: CHECK_SORT_ORDER.get(item["state"], 9))
    return checks, counts


def normalize_review(value: Any) -> str:
    raw = str(value or "").upper()
    if raw == "APPROVED":
        return "approved"
    if raw == "CHANGES_REQUESTED":
        return "changes_requested"
    if raw == "REVIEW_REQUIRED":
        return "review_required"
    return "none"


def normalize_mergeable(value: Any) -> str:
    raw = str(value or "").upper()
    if raw == "MERGEABLE":
        return "mergeable"
    if raw == "CONFLICTING":
        return "conflicting"
    return "unknown"


def normalize_pr(raw: dict[str, Any]) -> dict[str, Any] | None:
    number = raw.get("number")
    if isinstance(number, bool) or not isinstance(number, int) or number <= 0:
        return None
    url = safe_url(raw.get("url"))
    if not url:
        return None
    raw_state = str(raw.get("state") or "OPEN").upper()
    draft = raw.get("isDraft") is True
    if raw_state == "MERGED":
        state = "merged"
    elif raw_state == "CLOSED":
        state = "closed"
    elif draft:
        state = "draft"
    else:
        state = "open"

    mergeable = normalize_mergeable(raw.get("mergeable"))
    merge_state = str(raw.get("mergeStateStatus") or "UNKNOWN").lower()
    review_decision = normalize_review(raw.get("reviewDecision"))
    checks, summary = summarize_checks(raw.get("statusCheckRollup"))

    checks_ok = summary["failed"] == 0 and summary["pending"] == 0
    can_merge = (
        state == "open"
        and checks_ok
        and mergeable == "mergeable"
        and merge_state in ("clean", "has_hooks")
        and review_decision not in ("changes_requested", "review_required")
    )

    pr: dict[str, Any] = {
        "number": number,
        "title": str(raw.get("title") or f"PR #{number}"),
        "url": url,
        "state": state,
        "draft": draft,
        "base_ref": str(raw.get("baseRefName") or ""),
        "head_ref": str(raw.get("headRefName") or ""),
        "mergeable": mergeable,
        "merge_state": merge_state,
        "review_decision": review_decision,
        "checks": checks,
        "checks_summary": summary,
        "can_merge": can_merge,
    }
    head_oid = raw.get("headRefOid")
    if isinstance(head_oid, str) and HEX_OID_RE.match(head_oid):
        pr["head_oid"] = head_oid
    for field in ("additions", "deletions"):
        val = raw.get(field)
        if not isinstance(val, bool) and isinstance(val, int) and val >= 0:
            pr[field] = val
    return pr


def normalize_open_pr(raw: Any) -> dict[str, Any] | None:
    if not isinstance(raw, dict):
        return None
    number = raw.get("number")
    if isinstance(number, bool) or not isinstance(number, int) or number <= 0:
        return None
    url = safe_url(raw.get("url"))
    if not url:
        return None
    _, summary = summarize_checks(raw.get("statusCheckRollup"))
    return {
        "number": number,
        "title": str(raw.get("title") or f"PR #{number}"),
        "url": url,
        "draft": raw.get("isDraft") is True,
        "head_ref": str(raw.get("headRefName") or ""),
        "base_ref": str(raw.get("baseRefName") or ""),
        "merge_state": str(raw.get("mergeStateStatus") or "UNKNOWN").lower(),
        "review_decision": normalize_review(raw.get("reviewDecision")),
        "checks_summary": summary,
    }


def run_gh(
    gh_bin: str,
    args: list[str],
    cwd: Path,
    timeout: int,
) -> tuple[int, str, str]:
    env = {**os.environ, "GH_PROMPT_DISABLED": "1", "NO_COLOR": "1"}
    try:
        proc = subprocess.run(
            [gh_bin, *args],
            cwd=str(cwd),
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=env,
        )
        return proc.returncode, proc.stdout, proc.stderr
    except subprocess.TimeoutExpired:
        return 124, "", "Timed out waiting for GitHub CLI (gh)."
    except OSError as exc:
        return 127, "", str(exc)


class Provider:
    def __init__(
        self,
        publish: Callable[[dict[str, Any]], None],
        runner: Callable[[str, list[str], Path, int], tuple[int, str, str]] = run_gh,
        locate_gh: Callable[[], str | None] = find_gh,
    ) -> None:
        self._publish = publish
        self._run = runner
        self._locate_gh = locate_gh
        self._snapshot: dict[str, Any] = {
            "available": True,
            "loading": False,
            "other_prs": [],
        }

    def _emit(self, snapshot: dict[str, Any]) -> None:
        self._snapshot = snapshot
        self._publish(snapshot)

    def receive(self, packet: Any) -> None:
        if not isinstance(packet, dict):
            return
        if packet.get("from") != OWNER:
            return
        msg = packet.get("message")
        if not isinstance(msg, dict):
            return
        if msg.get("clear") is True and set(msg.keys()) == {"clear"}:
            self._emit({"available": True, "loading": False, "other_prs": []})
            return
        if "inspect" in msg and set(msg.keys()) <= {"inspect", "force", "reset"}:
            self._handle_inspect(msg.get("inspect"), reset=msg.get("reset") is True)
            return
        if "merge" in msg and set(msg.keys()) == {"merge"}:
            self._handle_merge(msg.get("merge"))

    def _handle_inspect(
        self,
        raw_path: Any,
        notice: str | None = None,
        reset: bool = False,
    ) -> None:
        resolved, problem = validate_worktree_path(raw_path)
        if resolved is None:
            self._emit({
                "available": False,
                "reason": problem or "Invalid worktree path.",
                "error_kind": "invalid_path",
                "loading": False,
                "other_prs": [],
            })
            return

        # Keep the caller's normalized path as the response key so symlinked
        # checkouts still match the worktree path the mod compares against.
        raw_clean = raw_path.strip() if isinstance(raw_path, str) else ""
        if len(raw_clean) > 1:
            raw_clean = raw_clean.rstrip("/\\") or "/"
        path_str = raw_clean or str(resolved)
        gh_bin = self._locate_gh()
        if not gh_bin:
            self._emit({
                "available": False,
                "reason": "GitHub CLI (gh) is not installed. Install it from https://cli.github.com and run `gh auth login`.",
                "error_kind": "missing_gh",
                "path": path_str,
                "loading": False,
                "other_prs": [],
            })
            return

        same_path = (
            not reset
            and self._snapshot.get("path") == path_str
            and self._snapshot.get("available") is True
        )
        loading_snap: dict[str, Any] = {
            "available": True,
            "path": path_str,
            "loading": True,
            "other_prs": self._snapshot.get("other_prs", []) if same_path else [],
        }
        if same_path and "pr" in self._snapshot:
            loading_snap["pr"] = self._snapshot["pr"]
        self._emit(loading_snap)

        code, stdout, stderr = self._run(
            gh_bin,
            ["pr", "view", "--json", PR_VIEW_FIELDS],
            resolved,
            INSPECT_TIMEOUT,
        )
        pr: dict[str, Any] | None = None
        if code == 0:
            try:
                parsed = json.loads(stdout)
            except json.JSONDecodeError:
                self._emit({
                    "available": False,
                    "reason": "Could not read GitHub CLI output.",
                    "error_kind": "error",
                    "path": path_str,
                    "loading": False,
                    "other_prs": [],
                })
                return
            if isinstance(parsed, dict):
                pr = normalize_pr(parsed)
        elif not is_no_pr_error(stderr):
            kind, reason = classify_gh_error(stderr)
            self._emit({
                "available": False,
                "reason": reason,
                "error_kind": kind,
                "path": path_str,
                "loading": False,
                "other_prs": [],
            })
            return

        other_prs: list[dict[str, Any]] = []
        list_code, list_out, list_err = self._run(
            gh_bin,
            [
                "pr",
                "list",
                "--author",
                "@me",
                "--state",
                "open",
                "--limit",
                "20",
                "--json",
                PR_LIST_FIELDS,
            ],
            resolved,
            INSPECT_TIMEOUT,
        )
        if list_code == 0:
            try:
                listed = json.loads(list_out)
            except json.JSONDecodeError:
                listed = []
            current_num = pr["number"] if pr else None
            if isinstance(listed, list):
                for entry in listed:
                    norm = normalize_open_pr(entry)
                    if norm is not None and norm["number"] != current_num:
                        other_prs.append(norm)
        elif pr is None:
            kind, reason = classify_gh_error(list_err)
            if kind in ("unauthenticated", "no_repo"):
                self._emit({
                    "available": False,
                    "reason": reason,
                    "error_kind": kind,
                    "path": path_str,
                    "loading": False,
                    "other_prs": [],
                })
                return

        result: dict[str, Any] = {
            "available": True,
            "path": path_str,
            "loading": False,
            "other_prs": other_prs,
        }
        if pr is not None:
            result["pr"] = pr
        if notice:
            result["notice"] = notice
        self._emit(result)

    def _handle_merge(self, req: Any) -> None:
        if not isinstance(req, dict):
            return
        if not set(req.keys()) <= {"path", "number", "method", "head_oid"}:
            return
        resolved, problem = validate_worktree_path(req.get("path"))
        if resolved is None:
            self._emit_merge_error(problem or "Invalid worktree path.")
            return
        number = req.get("number")
        if isinstance(number, bool) or not isinstance(number, int) or number <= 0:
            self._emit_merge_error("Invalid pull request number.")
            return
        method = req.get("method", "squash")
        if method not in VALID_METHODS:
            self._emit_merge_error("Unsupported merge method.")
            return
        head_oid = req.get("head_oid")
        if head_oid is not None and (not isinstance(head_oid, str) or not HEX_OID_RE.match(head_oid)):
            self._emit_merge_error("Invalid head commit SHA.")
            return

        gh_bin = self._locate_gh()
        if not gh_bin:
            self._emit_merge_error(
                "GitHub CLI (gh) is not installed. Open the PR on GitHub to merge it."
            )
            return

        busy_snap = dict(self._snapshot)
        busy_snap["busy"] = f"Merging #{number}…"
        busy_snap.pop("error", None)
        busy_snap.pop("notice", None)
        busy_snap.pop("merge_fallback", None)
        self._emit(busy_snap)

        args = ["pr", "merge", str(number), f"--{method}"]
        if head_oid:
            args.extend(["--match-head-commit", head_oid])

        code, stdout, stderr = self._run(gh_bin, args, resolved, MERGE_TIMEOUT)
        if code != 0:
            detail = first_line(stderr) or first_line(stdout) or f"Could not merge #{number}."
            self._emit_merge_error(detail)
            return

        self._handle_inspect(req.get("path"), notice=f"Merged #{number}.")

    def _emit_merge_error(self, message: str) -> None:
        snap = dict(self._snapshot)
        snap["loading"] = False
        snap.pop("busy", None)
        snap.pop("notice", None)
        snap["error"] = message
        snap["merge_fallback"] = True
        if "available" not in snap:
            snap["available"] = True
        if "other_prs" not in snap:
            snap["other_prs"] = []
        self._emit(snap)


def write_json(value: dict[str, Any]) -> None:
    sys.stdout.write(json.dumps(value, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def main() -> int:
    provider = Provider(write_json)
    for raw in sys.stdin:
        if len(raw.encode("utf-8", errors="ignore")) > MAX_LINE_BYTES:
            continue
        raw = raw.strip()
        if not raw:
            continue
        try:
            packet = json.loads(raw)
        except json.JSONDecodeError:
            continue
        provider.receive(packet)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

-- One CI check or commit status on a pull request.
export type Check = {
	name: string,
	-- "passed" | "failed" | "pending" | "skipped" | "cancelled".
	state: string,
	detail: string?,
	url: string?,
}

-- Aggregate counts of a pull request's checks.
export type CheckCounts = {
	total: number,
	passed: number,
	failed: number,
	pending: number,
	skipped: number,
	cancelled: number,
}

-- The current worktree branch's pull request.
export type PullRequest = {
	number: number,
	title: string,
	url: string,
	-- "draft" | "open" | "merged" | "closed".
	state: string,
	draft: boolean,
	base_ref: string,
	head_ref: string,
	head_oid: string?,
	-- "mergeable" | "conflicting" | "unknown".
	mergeable: string,
	-- Lowercase GitHub mergeStateStatus ("clean", "behind", "blocked", "dirty", ...).
	merge_state: string,
	-- "approved" | "changes_requested" | "review_required" | "none".
	review_decision: string,
	additions: number?,
	deletions: number?,
	checks: { Check },
	checks_summary: CheckCounts,
	can_merge: boolean,
}

-- Another open pull request authored by the signed-in user in the same repo.
export type OpenPull = {
	number: number,
	title: string,
	url: string,
	draft: boolean,
	head_ref: string,
	base_ref: string,
	merge_state: string,
	review_decision: string,
	checks_summary: CheckCounts,
}

export type Published = {
	available: boolean,
	reason: string?,
	-- "missing_gh" | "unauthenticated" | "no_repo" | "invalid_path" | "error".
	error_kind: string?,
	-- Worktree path this snapshot describes.
	path: string?,
	-- True while `gh` is refreshing this worktree.
	loading: boolean,
	-- Current branch's pull request, or nil if none exists yet.
	pr: PullRequest?,
	-- The signed-in user's other open pull requests in the same repository.
	other_prs: { OpenPull },
	-- In-flight action label, such as "Merging #42…".
	busy: string?,
	-- Outcome note after a successful action, such as "Merged #42.".
	notice: string?,
	-- Last action error (merge failure, etc.).
	error: string?,
	-- True when a merge failed so the UI offers an Open on GitHub fallback.
	merge_fallback: boolean?,
}

export type MergeRequest = {
	path: string,
	number: number,
	method: ("squash" | "merge" | "rebase")?,
	head_oid: string?,
}

export type Message = { inspect: string } | { inspect: string, force: boolean, reset: boolean? } | { clear: boolean } | { merge: MergeRequest }

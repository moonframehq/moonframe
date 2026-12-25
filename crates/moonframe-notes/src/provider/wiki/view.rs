//! The wiki loop's views: `wiki-runs`, `wiki-run` (one run with each
//! page's diff) and `lint`.

use {
    super::{LINT_ROWS, Status, load, summary, text},
    crate::{Error, History, Index, proposals, wiki},
    serde_json::{Value, json},
    std::path::Path,
};

/// The `wiki-runs`, `wiki-run` and `lint` views.
pub(in crate::provider) fn view(
    root: &Path,
    index: &Index,
    history: Option<&History>,
    kind: &str,
    query: &Value,
    today: &str,
) -> Result<Value, Error> {
    match kind {
        "wiki-runs" => {
            let runs = load(root);
            let rows: Vec<Value> = runs
                .iter()
                .rev()
                .filter(|run| run.status != Status::Dropped)
                .map(summary)
                .collect();
            Ok(json!({ "rows": rows }))
        },
        "wiki-run" => {
            let id = text(query, "run");
            let runs = load(root);
            let Some(run) = runs.iter().find(|run| run.id == id) else {
                return Ok(json!({ "run": id, "missing": true }));
            };
            let mut out = summary(run);
            let at = |oid: &Option<String>, path: &str| -> String {
                oid.as_ref()
                    .and_then(|oid| history?.read(oid, path).ok().flatten())
                    .unwrap_or_default()
            };
            // The first lines of each diff; `full` asks for all of them,
            // which the review shows before it lets the run be accepted.
            let max = if query.get("full").and_then(Value::as_bool) == Some(true) {
                usize::MAX
            } else {
                wiki::MAX_DIFF_LINES
            };
            let diff = |before: &str, after: &str| wiki::diff_upto(before, after, max);
            let cut = |lines: &[wiki::Line]| lines.iter().any(|line| line.tag == "more");
            let pages: Vec<Value> = run
                .pages
                .iter()
                .map(|page| {
                    let lines = diff(&at(&run.parent, &page.path), &at(&run.commit, &page.path));
                    json!({ "path": page.path, "change": page.change, "truncated": cut(&lines), "diff": lines })
                })
                .collect();
            let waiting = proposals::proposal_files(root, Some(id)).unwrap_or_default();
            let proposals: Vec<Value> = run
                .proposals
                .iter()
                .map(|p| {
                    let text = waiting.iter().map(|(_, w)| w).find(|w| w.id == p.id);
                    let lines = match text {
                        Some(w) if !p.applied => diff(w.base.as_deref().unwrap_or(""), &w.text),
                        _ if p.applied && p.commit.is_some() => {
                            diff(&at(&p.parent, &p.path), &at(&p.commit, &p.path))
                        },
                        _ if p.applied => diff(
                            &at(&run.accept_parent, &p.path),
                            &at(&run.accepted, &p.path),
                        ),
                        _ => Vec::new(),
                    };
                    json!({ "id": p.id, "path": p.path, "applied": p.applied, "new": p.new, "truncated": cut(&lines), "diff": lines })
                })
                .collect();
            out["pages"] = json!(pages);
            out["proposals"] = json!(proposals);
            Ok(out)
        },
        _ => lint(index, today),
    }
}

/// What the engine finds wrong with the wiki without an agent.
fn lint(index: &Index, today: &str) -> Result<Value, Error> {
    let mut unsourced = Vec::new();
    let mut stale = Vec::new();
    for page in index.provenance("wiki", 2_000)? {
        let row = json!({ "path": page.path, "title": page.title, "checked": page.checked });
        if !page.sourced && unsourced.len() < LINT_ROWS {
            unsourced.push(row.clone());
        }
        let old = page
            .checked
            .as_deref()
            .is_none_or(|day| wiki::stale(day, today));
        if old && stale.len() < LINT_ROWS {
            stale.push(row);
        }
    }
    Ok(json!({
        "orphans": index.orphans("wiki", LINT_ROWS)?,
        "unresolved": index.unresolved(LINT_ROWS)?,
        "unsourced": unsourced,
        "stale": stale,
        "stale_days": wiki::STALE_DAYS,
    }))
}

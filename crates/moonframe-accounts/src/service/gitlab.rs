//! GitLab.com REST v4. Project paths can contain slashes, so look up numeric
//! IDs and keep the same path escaping rules as the other services.

use super::{Call, Method::Get, Need, Sends, Service};

pub(super) const GITLAB: Service = Service {
    id: "gitlab",
    name: "GitLab",
    icon: "brand-gitlab",
    about: "Read merge requests, issues and pipelines on GitLab.com",
    access: "It can read your GitLab.com profile, projects, issues, merge requests, comments and pipelines, including private work. It cannot make changes.",
    origin: "https://gitlab.com",
    sends: Sends::Bearer,
    paths: &[
        // keep-sorted start
        (Get, "/api/v4/issues?"),
        (Get, "/api/v4/merge_requests?"),
        (Get, "/api/v4/projects/#/issues/#/notes?"),
        (Get, "/api/v4/projects/#/issues/#?"),
        (Get, "/api/v4/projects/#/issues?"),
        (Get, "/api/v4/projects/#/merge_requests/#/notes?"),
        (Get, "/api/v4/projects/#/merge_requests/#/pipelines?"),
        (Get, "/api/v4/projects/#/merge_requests/#?"),
        (Get, "/api/v4/projects/#/merge_requests?"),
        (Get, "/api/v4/projects/#/pipelines/#?"),
        (Get, "/api/v4/projects/#/pipelines?"),
        (Get, "/api/v4/projects?"),
        (Get, "/api/v4/user"),
        // keep-sorted end
    ],
    help: (
        "Make a token",
        "https://gitlab.com/-/user_settings/personal_access_tokens?name=Simple&scopes=read_api",
    ),
    hint: "glpat-… (read_api)",
    check: "/api/v4/user",
    check_body: None,
    login: |user| user["username"].as_str().map(str::to_owned),
    need,
    by_click: false,
    guide: "GitLab.com, GET only. /api/v4/user for your profile. /api/v4/merge_requests?scope=created_by_me&state=opened for your merge requests, scope=reviews_for_me for requested reviews. /api/v4/issues?scope=assigned_to_me&state=opened for assigned issues. Find a numeric project ID with /api/v4/projects?simple=true&membership=true&search=NAME or use project_id from a result. Under /api/v4/projects/ID use /issues or /merge_requests, append /IID (the project's iid, not id) for details and /notes for comments. Pipelines at /api/v4/projects/ID/pipelines?status=failed, /api/v4/projects/ID/pipelines/PIPELINE_ID or /api/v4/projects/ID/merge_requests/IID/pipelines. Use per_page=20&page=1 and percent-encode values. Answers over 1 MB are refused.",
};

fn need(call: &Call) -> Result<Need, String> {
    if call.body.is_some() {
        return Err("GitLab reads take no body".to_owned());
    }
    let (path, query) = call.path.split_once('?').unwrap_or((&call.path, ""));
    // Full project records can include runner registration tokens. Require
    // the short form and reject duplicate or escaped overrides of 'simple'.
    if path == "/api/v4/projects" {
        let mut simple = false;
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("simple", "true")) if !simple => simple = true,
                Some(("membership" | "search" | "page" | "per_page" | "owned" | "archived", _)) => {},
                _ => return Err("list projects with simple=true and optional membership, search, page, per_page, owned or archived".to_owned()),
            }
        }
        if !simple {
            return Err("list projects with simple=true".to_owned());
        }
    }
    Ok(Need::Read)
}

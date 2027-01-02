//! GitLab reads through the same account and chat consent as Settings.

use super::*;

fn need(method: Method, path: &str) -> Result<Need, String> {
    find("gitlab").unwrap().need(&Call {
        method,
        path: path.to_owned(),
        body: None,
    })
}

#[test]
fn gitlab_accepts_only_reads_at_gitlab_com() {
    let service = find("gitlab").unwrap();
    assert_eq!(service.origin, "https://gitlab.com");
    assert_eq!(service.sends, crate::service::Sends::Bearer);
    for path in [
        "/api/v4/user",
        "/api/v4/projects?membership=true&simple=true&search=two%20words",
        "/api/v4/merge_requests?scope=reviews_for_me&state=opened",
        "/api/v4/issues?scope=assigned_to_me&page=2",
        "/api/v4/projects/12/issues/7/notes",
        "/api/v4/projects/12/merge_requests/42",
        "/api/v4/projects/12/merge_requests/42/notes?per_page=20",
        "/api/v4/projects/12/merge_requests/42/pipelines",
        "/api/v4/projects/12/pipelines?status=failed",
        "/api/v4/projects/12/pipelines/456",
    ] {
        assert_eq!(need(Method::Get, path), Ok(Need::Read), "{path}");
        assert!(need(Method::Post, path).is_err(), "{path}");
        assert!(need(Method::Put, path).is_err(), "{path}");
    }
}

#[test]
fn gitlab_rejects_other_routes_and_full_project_records() {
    for path in [
        "https://elsewhere.example/api/v4/user",
        "//elsewhere.example/api/v4/user",
        "/api/v4/projects",
        "/api/v4/projects?membership=true",
        "/api/v4/projects?simple=true&simple=false",
        "/api/v4/projects?simple=true&%73imple=false",
        "/api/v4/projects/12",
        "/api/v4/projects/12/variables",
        "/api/v4/projects/12/issues/..",
        "/api/v4/projects/group%2Fname/merge_requests",
        "/api/v4/projects/#/merge_requests",
        "/api/v4/projects/12/merge_requests/42/merge",
        "/api/v4/projects/12/pipelines/456/variables",
        "/api/v4/issues?state=opened#fragment",
    ] {
        assert!(need(Method::Get, path).is_err(), "{path}");
    }
}

#[test]
fn gitlab_sign_in_and_chat_access_are_separate() {
    let mut rig = rig();
    let token = "glpat-sam-test";
    rig.say(
        "shell",
        json!({ "id": "in", "account": "gitlab", "token": token }),
    );
    assert_eq!(rig.reply("shell", "in")["login"], "sam");
    assert_eq!(rig.net.calls.lock().unwrap()[0].0, "gitlab /api/v4/user");
    let account = rig.accounts.connected().unwrap().remove(0);
    assert_eq!(account.title, "GitLab");
    assert_eq!(account.account.as_deref(), Some("sam"));
    assert!(!rig.published().to_string().contains(token));

    let request = |id, stored| {
        json!({
            "id": id,
            "request": { "account": "gitlab", "path": "/api/v4/merge_requests?state=opened", "stored": stored }
        })
    };
    rig.say("window-1", request("list", false));
    assert_eq!(rig.asks()[0].2, "access");
    assert_eq!(rig.calls(), 1);
    rig.answer(true);
    let reply = rig.reply("window-1", "list");
    assert_eq!(reply["status"], 200);
    assert!(!reply.to_string().contains(token));
    assert_eq!(rig.calls(), 2);
    rig.say(
        "window-1",
        json!({ "id": "write", "request": {
            "account": "gitlab", "method": "POST", "path": "/api/v4/projects/12/issues"
        }}),
    );
    assert_eq!(rig.reply("window-1", "write")["ok"], false);
    rig.say(
        "shell",
        json!({ "revoke": "window-1", "account": "gitlab" }),
    );
    rig.say("window-1", request("cache", true));
    assert_eq!(rig.reply("window-1", "cache")["ok"], false);
    assert_eq!(rig.calls(), 2);
}

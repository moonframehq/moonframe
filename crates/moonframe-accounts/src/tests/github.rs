//! GitHub over its REST API: reads that are kept, and asked about by their
//! `ETag`.

use {
    super::*,
    crate::fetch::{As, credential, https, over, request},
    moonframe_http::{Auth, Client, Next, Pace, Vault},
    moonframe_http_cache::{Bounds, Cache, Disk, Scope},
    std::path::PathBuf,
};

const PULLS: &str = "/repos/moonframehq/moonframe/pulls?state=open&per_page=30";

fn pulls(id: &str, stored: bool) -> Value {
    json!({ "id": id, "request": { "account": "github", "path": PULLS, "stored": stored } })
}

impl Rig {
    fn github(&mut self, id: &str, token: &str) {
        self.say(
            "shell",
            json!({ "id": id, "account": "github", "token": token }),
        );
        assert_eq!(self.reply("shell", id)["ok"], true);
        self.say("shell", json!({ "allow": "window-1", "account": "github" }));
    }

    fn ask(&mut self, id: &str, stored: bool) -> Value {
        self.say("window-1", pulls(id, stored));
        self.reply("window-1", id)
    }

    fn kept(&self) -> Vec<PathBuf> {
        let folders = std::fs::read_dir(self._dir.path().join("answers")).unwrap();
        folders
            .flat_map(|folder| std::fs::read_dir(folder.unwrap().path()).unwrap())
            .map(|file| file.unwrap().path())
            .collect()
    }
}

fn with_etag(etag: &str) -> Rig {
    let mut rig = rig();
    *rig.net.etag.lock().unwrap() = Some(etag.to_owned());
    rig.github("in", "ghp_a-token");
    rig
}

#[test]
fn an_unchanged_answer_comes_from_the_disk() {
    let mut rig = with_etag("\"one\"");
    let first = rig.ask("a", false);
    assert_eq!(
        (&first["status"], &first["tag"]),
        (&json!(200), &json!("\"one\""))
    );
    let before = rig.calls();
    // The stand-in now answers 304 to that tag: the status told is the kept one's.
    let again = rig.ask("b", false);
    assert_eq!(rig.calls(), before + 1, "asked each time");
    assert_eq!(
        (&again["status"], &again["body"]),
        (&first["status"], &first["body"])
    );

    let stored = rig.ask("c", true);
    assert_eq!(rig.calls(), before + 1, "not asked for what is stored");
    assert_eq!(stored["body"], first["body"]);
    assert!(stored["age"].as_u64().unwrap() < 60);

    *rig.net.etag.lock().unwrap() = Some("\"two\"".to_owned());
    assert_eq!(rig.ask("d", false)["tag"], "\"two\"");
    let kept = std::fs::read_to_string(&rig.kept()[0]).unwrap();
    assert!(!kept.contains("ghp_a-token"));
}

#[test]
fn what_is_stored_is_only_for_who_may_read_the_account() {
    let mut rig = with_etag("\"one\"");
    rig.ask("a", false);
    rig.say("window-2", pulls("b", true));
    assert_eq!(rig.reply("window-2", "b")["ok"], false);
    assert!(rig.asks().is_empty(), "looking asks the user nothing");
    rig.say(
        "shell",
        json!({ "revoke": "window-1", "account": "github" }),
    );
    assert_eq!(rig.ask("c", true)["ok"], false);
}

#[test]
fn signing_out_or_in_drops_what_was_stored() {
    let mut rig = with_etag("\"one\"");
    rig.ask("a", false);
    assert_eq!(rig.kept().len(), 1);
    rig.say(
        "shell",
        json!({ "id": "out", "account": "github", "sign_out": true }),
    );
    assert!(rig.reply("shell", "out")["ok"] == true && rig.kept().is_empty());
    rig.github("again", "ghp_another");
    assert_eq!(rig.ask("b", true)["ok"], false);
    rig.ask("c", false);
    rig.github("third", "ghp_a-third");
    assert!(rig.kept().is_empty());
}

#[test]
fn asked_too_often_it_is_left_alone_and_what_is_stored_stays() {
    let mut rig = rig();
    *rig.net.etag.lock().unwrap() = Some("\"one\"".to_owned());
    rig.github("token", "ghp_a-token");
    assert_eq!(rig.ask("a", false)["ok"], true);
    *rig.net.etag.lock().unwrap() = Some("\"two\"".to_owned());
    *rig.net.status.lock().unwrap() = 429;
    let calls = rig.net.calls.lock().unwrap().len();
    for id in ["b", "c"] {
        let reply = rig.ask(id, false);
        let error = reply["error"].as_str().unwrap();
        assert!(error.starts_with("GitHub was asked too often"), "{error}");
    }
    // The second never left.
    assert_eq!(rig.net.calls.lock().unwrap().len(), calls + 1);
    assert_eq!(rig.ask("d", true)["ok"], true);
    // Another account is not held back by it.
    *rig.net.status.lock().unwrap() = 200;
    rig.github("again", "ghp_another");
    assert_eq!(rig.ask("e", false)["ok"], true);
}

#[test]
fn a_layer_added_while_it_runs_sees_requests_without_their_token() {
    let mut rig = rig();
    rig.github("token", "ghp_a-token");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let on = seen.clone();
    rig.accounts
        .client
        .push("log", move |request: Request, next: Next<'_>| {
            on.lock().unwrap().push(format!("{request:?}"));
            next.run(request)
        });
    assert_eq!(rig.ask("a", false)["ok"], true);
    rig.accounts.client.remove("log");
    assert_eq!(rig.ask("b", false)["ok"], true);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains(PULLS), "{}", seen[0]);
    assert!(!seen[0].contains("ghp_"), "{}", seen[0]);
    let calls = rig.net.calls.lock().unwrap();
    assert_eq!(calls.last().unwrap().1, "ghp_a-token");
}

#[test]
fn rest_paths_only_read_and_take_a_plain_query() {
    let need = |method, path: &str| {
        find("github").unwrap().need(&Call {
            method,
            path: path.to_owned(),
            body: None,
        })
    };
    for path in [
        PULLS,
        "/issues",
        "/repos/a/b/pulls/12/files?page=2",
        "/search/issues?q=is:pr+author:@me",
    ] {
        assert_eq!(need(Method::Get, path), Ok(Need::Read), "{path}");
        assert!(need(Method::Put, path).is_err(), "{path}");
    }
    for path in [
        "/repos/a/b/pulls?q=a b",
        "/repos/a/b/pulls?q=a#b",
        "/repos/a/b/pulls?q=a\r\nHost:x",
        "/repos/a/../pulls",
        "/repos/a/b/actions/secrets",
        "/user/emails?per_page=1",
        "//evil.example/issues",
    ] {
        assert!(need(Method::Get, path).is_err(), "{path}");
    }
}

#[test]
fn github_reads_by_queries_and_names_what_it_changes() {
    let need = |method: Method, path: &str, body: Value| {
        find("github").unwrap().need(&Call {
            method,
            path: path.to_owned(),
            body: Some(body),
        })
    };
    let query = |text: &str| need(Method::Post, "/graphql", json!({ "query": text }));
    assert_eq!(query("query { viewer { login } }"), Ok(Need::Read));
    for text in [
        "mutation { x }",
        "query A { viewer { login } } mutation B { x }",
        "subscription { x }",
    ] {
        assert!(query(text).is_err(), "{text}");
    }
    assert!(need(Method::Post, "/graphql", json!({ "id": "stored" })).is_err());
    let change = |what: &str| Ok(Need::Change(what.to_owned()));
    let pull = "/repos/harbor/desk.app/pulls/482";
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        need(Method::Put, &format!("{pull}/merge"), json!({ "sha": sha })),
        change("merge pull request #482 of harbor/desk.app at commit 0123456")
    );
    // A yes is for the commit that was read, so both have to name it whole.
    let not_hex = "z".repeat(40);
    for commit in [json!(null), json!("0123456"), json!(not_hex), json!(7)] {
        for (method, action, body) in [
            (Method::Put, "merge", json!({ "sha": commit })),
            (
                Method::Post,
                "reviews",
                json!({ "event": "APPROVE", "commit_id": commit }),
            ),
        ] {
            let path = format!("{pull}/{action}");
            assert!(need(method, &path, body).is_err(), "{action} {commit}");
        }
    }
    assert_eq!(
        need(
            Method::Post,
            &format!("{pull}/reviews"),
            json!({ "event": "APPROVE", "commit_id": sha })
        ),
        change("approve pull request #482 of harbor/desk.app at commit 0123456")
    );
    assert_eq!(
        need(
            Method::Post,
            "/repos/harbor/desk/issues/7/comments",
            json!({ "body": "Thanks" })
        ),
        change("comment on #7 of harbor/desk")
    );
    for path in [
        "/repos/harbor/desk/pulls/482/merge?x",
        "/repos/harbor/desk/pulls/x/merge",
        "/repos/harbor/../pulls/482/merge",
        "/repos/harbor/a%2fb/pulls/482/merge",
        "/repos/harbor//pulls/482/merge",
        "/repos/harbor/desk/pulls/482/merge/more",
        "/repos/*/*/pulls/*/merge",
    ] {
        assert!(
            need(Method::Put, path, json!({ "sha": sha })).is_err(),
            "{path}"
        );
    }
    assert!(need(Method::Post, &format!("{pull}/merge"), json!({})).is_err());
}

/// Against GitHub itself: `GITHUB_TOKEN=$(gh auth token) cargo test -p
/// moonframe-accounts live_github -- --ignored --nocapture`.
#[test]
#[ignore = "needs the network and GITHUB_TOKEN"]
fn live_github_sends_an_unchanged_answer_once() {
    let token = SecretString::from(std::env::var("GITHUB_TOKEN").unwrap());
    let github = find("github").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let disk = Disk::open(dir.path().join("http"), Bounds::default()).unwrap();
    let cache = Arc::new(Cache::new(disk));
    let vault = Vault::default();
    let client = Arc::new(Client::signed(https(), Auth::new(vault.clone())));
    client.push("cache", cache.clone());
    client.push("pace", Pace::default());
    // Nearest the network, it sees what GitHub itself answers.
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = sent.clone();
    client.push("log", move |request: Request, next: Next<'_>| {
        assert!(!request.headers.contains_key(header::AUTHORIZATION));
        let response = next.run(request)?;
        seen.lock().unwrap().push(response.status);
        Ok(response)
    });
    let fetch = over(client);
    // A release list hardly changes while this runs.
    let call = Call {
        method: Method::Get,
        path: "/repos/rust-lang/rust/releases?per_page=5".to_owned(),
        body: None,
    };
    assert_eq!(github.need(&call), Ok(Need::Read));
    let signed = vault.keep(credential(github, token));
    let by = As {
        account: signed.account(),
        scope: Some(Scope {
            server: "github".to_owned(),
            revision: "live".to_owned(),
            generation: cache.generation(),
            changes: false,
        }),
    };
    let ask = || {
        let started = Instant::now();
        let answer = fetch(github, &call, &by).unwrap();
        println!(
            "GitHub answered {:?} in {:?}",
            sent.lock().unwrap().last(),
            started.elapsed()
        );
        answer
    };
    let (first, again) = (ask(), ask());
    let started = Instant::now();
    let (stored, _) = cache.stored(&request(github, &call, &by)).unwrap();
    println!("the disk alone: {:?}", started.elapsed());
    assert_eq!(*sent.lock().unwrap(), [200, 304]);
    assert_eq!(first, again);
    assert_eq!(first, crate::fetch::answer(stored));
    assert!(first.body.as_array().is_some_and(|all| all.len() == 5));
}

//! Exercise the private protocol on real Git files and a local bare remote.

use {
    super::*,
    moonframe_providers::Event,
    std::sync::{Arc, mpsc},
};

const PANE: &str = "git-workspace#git-0011223344556677";

struct Pane {
    fixture: Fixture,
    projects: Projects,
    host: Handle,
    replies: mpsc::Receiver<Value>,
}

impl Pane {
    fn new() -> Self {
        let fixture = Fixture::new();
        let mut projects = fixture.projects();
        projects.config.writers.clear();
        let (tx, replies) = mpsc::channel();
        let settings = Data::map([("git_workspace", true.into())]);
        let host = Handle::new(
            "projects",
            fixture.temp.path(),
            settings,
            Arc::new(move |event| {
                let Event::Sent { to, msg, .. } = event else {
                    panic!("a Git reply was made public")
                };
                assert_eq!(to, PANE);
                tx.send(to_json(&msg)).unwrap();
            }),
        );
        projects.host = Some(host.clone());
        Self {
            fixture,
            projects,
            host,
            replies,
        }
    }

    fn ask(&mut self, mut msg: Value) -> Value {
        if msg["project"].is_null() {
            msg["project"] = json!(self.fixture.path());
        }
        msg["request"] = json!(7);
        self.projects.workspace(&self.host, PANE, msg.clone());
        for _ in 0..500 {
            self.projects.collect();
            if let Ok(reply) = self.replies.try_recv() {
                assert_eq!(reply["request"], 7);
                assert_eq!(reply["project"], msg["project"]);
                assert_eq!(reply["git_reply"], msg["git"]);
                assert!(self.projects.action.is_none());
                return reply;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no reply to {msg}")
    }

    fn data(&mut self, msg: Value) -> Value {
        let mut answer = self.ask(msg);
        assert!(answer["error"].is_null(), "{answer}");
        answer["data"].take()
    }

    fn status(&mut self) -> Value {
        self.data(json!({"git":"status"}))
    }

    fn preview(&mut self, file: &str, staged: bool) -> (Value, Value) {
        let mut msg = json!({"git":"diff", "file":file, "staged":staged, "revision": self.status()["revision"]});
        let data = self.data(msg.clone());
        msg["version"] = data["version"].clone();
        msg["git"] = json!(if staged {
            "unstage"
        } else {
            "stage"
        });
        (msg, data)
    }

    fn run(&self, args: &[&str]) {
        sh(&self.fixture.repo, args);
    }

    fn git(&self, args: &[&str]) -> String {
        git::git(&self.fixture.path(), args).unwrap()
    }

    fn file(&self, name: &str, content: &str) {
        fs::write(self.fixture.repo.join(name), content).unwrap();
    }
}

#[test]
fn only_guarded_instances_get_private_replies_and_they_are_not_generic_writers() {
    let mut pane = Pane::new();
    let mut msg = json!({"git":"status", "project":pane.fixture.path()});
    let disabled = Handle::new(
        "projects",
        pane.fixture.temp.path(),
        Data::Nil,
        Arc::new(|_| panic!("workspace was not enabled")),
    );
    pane.projects.workspace(&disabled, PANE, msg.clone());
    let fake = [
        "window-1#shown",
        "git-workspace",
        "git-workspace#",
        "git-workspace#shown",
        "git-workspace#git-0011223344556677/child",
        "git-workspace#git-0011223344556677#x",
        "window-1/git-workspace#git-0011223344556677",
        "git-workspace-other#git-0011223344556677",
    ];
    for from in fake {
        pane.projects.workspace(&pane.host, from, msg.clone());
    }
    assert!(pane.replies.try_recv().is_err());
    for action in ["commit", "push", "pull", "worktree"] {
        assert!(!pane.projects.may_write(PANE, action));
    }
    msg["project"] = json!(outside(&pane.fixture));
    let refused = pane.ask(msg);
    assert!(refused["error"].is_string() && !refused.to_string().contains("secret.txt"));
    pane.file("a.txt", "new\n");
    let (mut stage, _) = pane.preview("a.txt", false);
    stage["project"] = json!(pane.fixture.path());
    for from in fake {
        pane.projects.workspace(&pane.host, from, stage.clone());
        assert!(pane.projects.running.is_none());
    }
    assert!(pane.git(&["diff", "--cached"]).is_empty());
}

#[test]
fn a_literal_file_only_and_an_index_only_commit_even_after_global_selection_changes() {
    let mut pane = Pane::new();
    pane.file("a.txt", "keep this unstaged\n");
    // '[' and ']' are pathspec wildcards unless explicitly disabled.
    let path = "-note[1].txt";
    pane.file(path, "reviewed\n");
    pane.file("-note1.txt", "unrelated\n");
    let (stage, diff) = pane.preview(path, false);
    assert!(diff["lines"].to_string().contains("+reviewed"), "{diff}");
    let other = pane.fixture.repo.with_file_name("other");
    fs::create_dir(&other).unwrap();
    sh(&other, &["init", "-q"]);
    pane.projects.receive("window-1", &json!({"select":other}));
    pane.data(stage);
    assert_eq!(pane.git(&["diff", "--cached", "--name-only"]).trim(), path);
    pane.file(path, "uncommitted edit\n");
    let (unstage, staged) = pane.preview(path, true);
    assert!(staged["lines"].to_string().contains("+reviewed"));
    let (_, work) = pane.preview(path, false);
    assert!(work["lines"].to_string().contains("+uncommitted edit"));
    pane.data(unstage);
    assert!(pane.git(&["diff", "--cached"]).is_empty());
    let (stage, _) = pane.preview(path, false);
    pane.data(stage);
    let revision = pane.status()["revision"].clone();
    pane.data(json!({"git":"commit", "message":"-m literal", "revision":revision}));
    assert_eq!(pane.git(&["log", "-1", "--format=%s"]).trim(), "-m literal");
    assert_eq!(pane.git(&["show", "HEAD:a.txt"]), "one\ntwo\n");
    assert!(pane.git(&["status", "--porcelain"]).contains("-note1.txt"));
    // As paths: Windows may write one with either separator.
    let select = pane.projects.state.select.as_deref();
    assert_eq!(select.map(Path::new), Some(other.as_path()));
}

#[test]
fn stale_previews_branch_changes_and_replaced_index_entries_fail_closed() {
    let mut pane = Pane::new();
    pane.file("a.txt", "one\n");
    let (stage, _) = pane.preview("a.txt", false);
    pane.file("a.txt", "two\n");
    assert!(pane.ask(stage)["error"].is_string());
    let rev = pane.status()["revision"].clone();
    for file in ["../a.txt", ":(glob)*", ".git/config", "build/ignored"] {
        let reply = pane.ask(json!({"git":"diff", "revision":rev, "file":file, "staged":false}));
        assert!(reply["error"].is_string());
    }
    let (stage, _) = pane.preview("a.txt", false);
    pane.run(&["checkout", "-qb", "other"]);
    assert!(pane.ask(stage)["error"].is_string());
    pane.run(&["add", "a.txt"]);
    let revision = pane.status()["revision"].clone();
    pane.file("a.txt", "three\n");
    pane.run(&["add", "a.txt"]);
    assert!(
        pane.ask(json!({"git":"commit", "message":"stale", "revision":revision}))["error"]
            .is_string()
    );
    assert_eq!(pane.git(&["log", "-1", "--format=%s"]).trim(), "First");
}

#[test]
fn local_branches_and_historical_patches_are_read_only() {
    let mut pane = Pane::new();
    pane.run(&["branch", "topic"]);
    let status = pane.status();
    assert!(
        status["branches"]
            .as_array()
            .unwrap()
            .contains(&json!("topic"))
    );
    let mut msg = json!({"git":"history", "branch":"topic", "revision":status["revision"]});
    let log = pane.data(msg.clone());
    assert_eq!(log[0]["subject"], "First");
    msg["git"] = json!("show");
    msg["sha"] = log[0]["sha"].clone();
    let diff = pane.data(msg.clone());
    assert!(diff["lines"].to_string().contains("+one"), "{diff}");
    msg["sha"] = json!("--output=stolen");
    assert!(pane.ask(msg)["error"].is_string());
    assert_eq!(pane.git(&["branch", "--show-current"]).trim(), "main");
}

#[test]
fn push_and_fast_forward_pull_use_origin_and_the_reviewed_local_branch() {
    let mut pane = Pane::new();
    let remote = pane.fixture.temp.path().join("origin.git");
    let url = remote.to_str().unwrap();
    pane.run(&["init", "--bare", "-q", "-b", "main", url]);
    pane.run(&["remote", "add", "origin", url]);
    let status = pane.status();
    assert_eq!(status["sync"], true);
    assert!(!status.to_string().contains(url));
    let push = json!({"git":"push", "revision":status["revision"], "branch":"other", "force":true});
    pane.data(push);
    let peer = pane.fixture.temp.path().join("peer");
    pane.run(&["clone", "-q", url, peer.to_str().unwrap()]);
    fs::write(peer.join("a.txt"), "from origin\n").unwrap();
    sh(&peer, &[
        "-c",
        "user.name=Peer",
        "-c",
        "user.email=peer@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qam",
        "Remote",
    ]);
    sh(&peer, &["push", "-q"]);
    let revision = pane.status()["revision"].clone();
    pane.data(json!({"git":"pull", "revision":revision}));
    assert_eq!(pane.git(&["show", "HEAD:a.txt"]), "from origin\n");
    let stale = pane.status()["revision"].clone();
    pane.run(&["remote", "set-url", "origin", "other-location"]);
    assert!(pane.ask(json!({"git":"push", "revision":stale}))["error"].is_string());
}

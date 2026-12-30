//! What a click on the page does when it cannot simply be done, with a real
//! scheduler. The clicks that work are in `tests/peer/schedules.rs`.
use {
    super::*,
    std::process::{Child, Command, Stdio},
};

const RUN: &str = "MOONFRAME_TEST_SCHEDULER";

/// Not a test: the scheduler the others start, as this program run again.
#[test]
fn scheduler_program() {
    let Ok(args) = std::env::var(RUN) else {
        return;
    };
    moonframe_scheduler::run(args.split('\n').map(str::to_owned).collect()).unwrap();
}

fn program(op: &str, home: &Home) -> Command {
    let mut program = Command::new(std::env::current_exe().unwrap());
    program
        .args(["--exact", "--nocapture"])
        .arg("scheduler::tests::clicks::scheduler_program")
        .env(RUN, format!("{op}\n{}", home.dir.display()));
    program
}

struct Page {
    worker: Worker,
    service: Child,
    _folder: tempfile::TempDir,
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = self.service.kill();
        let _ = self.service.wait();
    }
}

impl Page {
    /// With one approved schedule that wakes the chat `1-1`.
    fn new() -> Self {
        let (folder, worker) = worker(conversation());
        let home = &worker.home;
        fs::remove_dir(&home.dir).unwrap();
        let out = program("init", home).output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        let token = said
            .split_whitespace()
            .find(|word| word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit()));
        save(&home.dir.join("operator"), token.unwrap()).unwrap();
        save(&home.dir.join("enabled"), "1").unwrap();
        let service = program("serve", home)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while moonframe_scheduler::connect(&home.dir).is_err() {
            assert!(Instant::now() < end, "the scheduler did not start");
            thread::sleep(Duration::from_millis(10));
        }
        let mut page = Self {
            worker,
            service,
            _folder: folder,
        };
        let data = page.ask(json!({"scheduler":"create","chat":"1-1","title":"Check",
            "message":"Look.","time":"03:00","zone":"UTC"}));
        let review = &data["reviews"][0];
        let data = page.ask(
            json!({"scheduler":"approve","review_id":review["review_id"],
            "identity":review["identity"]}),
        );
        assert_eq!(data["jobs"][0]["state"], "active", "{data}");
        page
    }

    fn ask(&mut self, message: V) -> V {
        self.worker.update(&message).unwrap()
    }

    fn click(&mut self, op: &str, job: &V) -> V {
        self.ask(json!({"scheduler":op,"job_id":job["job_id"],"revision":job["revision"]}))
    }

    fn job(&mut self) -> V {
        self.ask(json!({"scheduler":"refresh"}))["jobs"][0].take()
    }

    /// The chat is another than was approved from here on.
    fn change_chat(&self) {
        lock(&self.worker.shared).chats[0].agent = "codex".into();
    }
}

#[test]
fn resuming_for_a_changed_chat_waits_for_approval_and_asks_once() {
    let mut page = Page::new();
    let job = page.job();
    let paused = page.click("pause", &job)["jobs"][0].clone();
    assert_eq!(paused["state"], "paused");
    page.change_chat();

    let data = page.click("resume", &paused);
    assert_eq!(data["jobs"][0]["state"], "paused", "{data}");
    let review = data["reviews"][0].clone();
    assert_eq!(review["operation"], "resume");
    assert_eq!(review["identity"]["agent"], "codex", "what is approved now");
    let said = data["error"].as_str().unwrap();
    assert!(said.contains("no longer as you approved it"), "{said}");

    // Again: the same card, not one more.
    let data = page.click("resume", &paused);
    let cards = data["reviews"].as_array().unwrap();
    assert_eq!(cards.len(), 1, "{data}");
    assert_eq!(cards[0]["review_id"], review["review_id"]);

    let data = page.ask(
        json!({"scheduler":"approve","review_id":review["review_id"],
        "identity":review["identity"]}),
    );
    assert_eq!(data["jobs"][0]["state"], "active", "{data}");
    assert!(data["error"].is_null(), "{data}");
}

#[test]
fn a_click_on_what_has_changed_does_nothing_and_can_be_dismissed() {
    let mut page = Page::new();
    let job = page.job();
    let paused = page.click("pause", &job)["jobs"][0].clone();
    page.click("resume", &paused);

    // The page still showed the paused job.
    let data = page.click("delete", &paused);
    assert_eq!(data["jobs"][0]["state"], "active", "{data}");
    assert_eq!(data["reviews"], json!([]));
    assert_eq!(data["refused"], true);
    let said = data["error"].as_str().unwrap().to_owned();
    assert!(said.contains("just changed"), "{said}");

    // Stays through what the page asks by itself, until the person is done.
    assert_eq!(page.ask(json!({"scheduler":"refresh"}))["error"], said);
    let data = page.ask(json!({"scheduler":"dismiss"}));
    assert!(data["error"].is_null(), "{data}");
    assert_eq!(data["refused"], false);
}

#[test]
fn a_run_refused_here_leaves_no_request_behind() {
    let mut page = Page::new();
    let job = page.job();
    page.change_chat();
    let data = page.click("run_now", &job);
    assert_eq!(data["refused"], true, "{data}");
    assert_eq!(data["reviews"], json!([]), "declined again");
    assert_eq!(data["jobs"][0]["state"], "active");
    assert!(data["jobs"][0]["last_at"].is_null(), "it did not run");
}

#[test]
fn what_the_scheduler_answers_is_put_in_words() {
    for (code, op) in [
        ("conflict", "pause"),
        ("invalid", "resume"),
        ("invalid", "create"),
        ("rate limited", "delete"),
        ("stale lease", "run_now"),
    ] {
        let said = words(op, code);
        assert!(!said.contains(code) && said.ends_with('.'), "{said}");
    }
    let own = anyhow::anyhow!("Open the original conversation and refresh.");
    assert_eq!(
        super::super::clicks::plainly("resume", &own),
        own.to_string()
    );
}

fn words(op: &str, code: &str) -> String {
    super::super::clicks::plainly(op, &anyhow::anyhow!("Scheduler: {code}"))
}

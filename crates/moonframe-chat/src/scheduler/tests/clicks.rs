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

/// The form for a schedule that wakes the chat `1-1`.
fn wake(text: &str) -> V {
    json!({"scheduler":"save","token":1,"kind":"wake_conversation","chat":"1-1","title":"Check",
        "text":text,"lasts":"30d",
        "trigger":{"kind":"calendar","days":"daily","time":"03:00","zone":"UTC"}})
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
        let data = page.ask(wake("Look."));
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
        ("invalid", "save"),
        ("conflict", "save"),
        ("rate limited", "delete"),
        ("stale lease", "run_now"),
    ] {
        let said = words(op, code);
        assert!(!said.contains(code) && said.ends_with('.'), "{said}");
    }
    let own = anyhow::anyhow!("Open the chat first, then try again.");
    assert_eq!(
        super::super::clicks::plainly("resume", &own),
        own.to_string()
    );
}

fn words(op: &str, code: &str) -> String {
    super::super::clicks::plainly(op, &anyhow::anyhow!("Scheduler: {code}"))
}

#[test]
fn the_form_saves_at_once_and_edits_what_is_there() {
    let mut page = Page::new();
    let job = page.job();
    assert_eq!(job["revision"], 1);
    let mut form = wake("Look twice.");
    form["job_id"] = job["job_id"].clone();
    form["revision"] = job["revision"].clone();
    form["token"] = json!(7);
    form["trigger"] = json!({"kind":"every","seconds":7200});
    let data = page.ask(form.clone());
    assert_eq!(data["saved"], json!({"token":7,"ok":true}), "{data}");
    assert_eq!(data["reviews"], json!([]));
    let jobs = data["jobs"].as_array().unwrap();
    assert_eq!((jobs.len(), &jobs[0]["revision"]), (1, &json!(2)));
    assert_eq!(jobs[0]["plan"]["delivery"]["instruction"], "Look twice.");
    assert_eq!(jobs[0]["plan"]["trigger"]["seconds"], 7200);
    assert!(page.ask(json!({"scheduler":"refresh"}))["saved"].is_null());

    // It has changed since the form was opened.
    let data = page.ask(form.clone());
    assert_eq!(data["saved"]["ok"], false);
    let said = data["error"].as_str().unwrap();
    assert!(said.contains("changed while"), "{said}");

    // Now a reminder, once, which wakes no one.
    form["revision"] = json!(2);
    form["kind"] = json!("notify");
    form["trigger"] = json!({"kind":"at","day":"2999-01-02","time":"08:15"});
    let data = page.ask(form);
    let job = &data["jobs"][0];
    assert_eq!(job["once"], json!({"day":"2999-01-02","time":"08:15"}));
    assert_eq!(
        job["plan"]["delivery"],
        json!({"kind":"notify","when":"success"})
    );
}

#[test]
fn editing_for_a_changed_chat_waits_for_approval() {
    let mut page = Page::new();
    let job = page.job();
    page.change_chat();
    let mut form = wake("Look twice.");
    form["job_id"] = job["job_id"].clone();
    form["revision"] = job["revision"].clone();
    // Twice: one card.
    page.ask(form.clone());
    let data = page.ask(form);
    assert_eq!(data["saved"]["ok"], true);
    assert_eq!(data["jobs"][0]["revision"], 1, "{data}");
    let cards = data["reviews"].as_array().unwrap();
    assert_eq!(cards.len(), 1, "{data}");
    assert_eq!(cards[0]["operation"], "edit");
    assert_eq!(cards[0]["identity"]["agent"], "codex");
}

/// The person's own click is no approval of a plugin they have not been told
/// of, which took the name of the one they approved.
#[cfg(feature = "events")]
#[test]
fn events_of_another_plugin_wait_for_approval() {
    let mut page = Page::new();
    let (streams, store) = events::weather(&page.worker.home);
    page.worker.streams = streams;
    store.comes_from("packages/ada/weather");
    page.ask(json!({"scheduler":"refresh"}));
    let plan = json!({"title":"Rain","trigger":{"kind":"every","seconds":3600},
        "action":{"id":"source.latest","version":1,"input":{"source":"event:weather/reading"}},
        "delivery":{"kind":"notify","when":"changed"}});
    let mut rpc = page.worker.home.rpc(McpRole::Agent).unwrap();
    let asked = json!({"request_id":request(),"plan":plan});
    let review = rpc.call("schedule_propose", asked).unwrap();
    // Its newest event is not known: one there already would count as new.
    let approve = json!({"scheduler":"approve","review_id":review["review_id"]});
    store.publish(2);
    store.fails(true);
    let said = page.worker.update(&approve).unwrap_err().to_string();
    assert!(said.contains("could not be read"), "{said}");
    let data = page.ask(json!({"scheduler":"refresh"}));
    assert_eq!(data["reviews"].as_array().unwrap().len(), 1, "{data}");
    store.fails(false);
    let data = page.ask(approve);
    let rain = |data: &V| {
        let mut jobs = data["jobs"].as_array().unwrap().iter();
        jobs.find(|job| job["title"] == "Rain" || job["title"] == "Rain again")
            .unwrap()
            .clone()
    };
    let form = |job: &V, title: &str| {
        json!({"scheduler":"save","token":1,"kind":"notify","title":title,"text":"Rain.",
            "job_id":job["job_id"],"revision":job["revision"],"trigger":{"kind":"every","seconds":7200}})
    };
    // Of the one approved, an edit needs no more.
    let job = rain(&data);
    let data = page.ask(form(&job, "Rain again"));
    assert_eq!(data["reviews"], json!([]), "{data}");
    let job = rain(&data);
    assert_eq!(job["revision"], 2);

    store.comes_from("packages/bob/weather");
    let data = page.ask(form(&job, "Rain"));
    assert_eq!(rain(&data)["revision"], 2, "{data}");
    assert_eq!(data["reviews"][0]["package"], "packages/bob/weather");
    let said = data["error"].as_str().unwrap();
    assert!(said.contains("another plugin"), "{said}");

    // Nor may a pause and a resume do it.
    let data = page.click("pause", &job);
    let paused = rain(&data);
    assert_eq!(paused["state"], "paused", "{data}");
    let data = page.click("resume", &paused);
    assert_eq!(rain(&data)["state"], "paused", "{data}");
}

#[test]
fn a_form_the_scheduler_refuses_leaves_nothing_behind() {
    let mut page = Page::new();
    let mut form = wake("Look.");
    form["chat"] = json!("9-9");
    let data = page.ask(form.clone());
    assert_eq!(data["error"], "Open the chat first, then try again.");
    form["chat"] = json!("1-1");
    // It would stop before it runs.
    form["trigger"] = json!({"kind":"every","seconds":172_800});
    form["lasts"] = json!("1d");
    let data = page.ask(form);
    assert_eq!(data["saved"]["ok"], false);
    assert!(data["error"].as_str().unwrap().contains("Check when"));
    assert_eq!(data["reviews"], json!([]));
    assert_eq!(data["jobs"].as_array().unwrap().len(), 1);
}

#[test]
fn a_refresh_error_after_saving_keeps_saved_ok_true() {
    let mut page = Page::new();
    let previous = page.ask(json!({"scheduler":"refresh"}));
    let mut form = wake("Look again.");
    form["token"] = json!(9);
    let mut saved = json!({"token":9,"ok":false});
    let (mut rpc, events) = page
        .worker
        .perform(&form, "save", &mut saved)
        .unwrap()
        .unwrap();
    assert_eq!(saved, json!({"token":9,"ok":true}));

    // The daemon dies before the follow-up refresh reads the updated page.
    let _ = page.service.kill();
    let _ = page.service.wait();
    let err = page
        .worker
        .snapshot(&mut rpc, "save", saved.clone(), events)
        .unwrap_err();
    let data = page.worker.fallback(&previous, "save", saved, &err);
    assert_eq!(data["saved"], json!({"token":9,"ok":true}));
    assert_eq!(data["refused"], false);
    assert!(data["error"].is_string(), "{data}");
    assert!(!data["error"].as_str().unwrap().contains("Check when"));
}

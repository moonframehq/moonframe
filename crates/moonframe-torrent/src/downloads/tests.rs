#![allow(clippy::unwrap_used)]
use super::*;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

#[derive(Default)]
struct Mock {
    reads: Vec<String>,
    controls: Vec<Action>,
    limits: Vec<(String, String, u32)>,
    fail: bool,
}

impl Web for Mock {
    fn open(account: Account) -> Result<(Self, Api, String), Failure> {
        assert_eq!(account.url, "https://configured.example");
        assert_eq!(account.username, "leaked username");
        assert_eq!(account.password, "leaked password");
        Ok((Self::default(), Api::parse("2.11"), "v5".into()))
    }

    fn read(&mut self, path: &str) -> Result<Value, Failure> {
        self.reads.push(path.to_owned());
        if self.fail {
            return Err(Failure::Network("leaked error".into()));
        }
        match path {
            "sync/maindata?rid=0" => Ok(json!({
                "rid":1, "full_update":true,
                "server_state":{"dl_info_speed":2048,"engine_problem":"leaked problem"},
                "torrents":{
                    (A):{"name":"Alpha","dlspeed":42,"tags":"linux","state":"downloading",
                        "tracker":"https://tracker.example/leaked","dl_limit":1024},
                    (B):{"name":"Beta","dlspeed":1024,"state":"stoppedUP","progress":1.0},
                    "all":{"name":"leaked fake torrent"},
                    "a&hash=all":{"name":"leaked unsafe torrent"}
                }
            })),
            "sync/maindata?rid=1" => {
                let state = match self.controls.last() {
                    Some(Action::Stop(_)) => "stoppedDL",
                    _ => "downloading",
                };
                Ok(json!({"rid":1,"torrents":{(A):{"state":state}}}))
            },
            "app/preferences" => Ok(json!({"dl_limit":4096, "max_ratio":1.4,
                "proxy_password":"leaked password", "web_ui_username":"leaked user",
                "up_limit":"leaked malformed limit"
            })),
            "rss/rules" => Ok(json!({"Linux":{
                "enabled":true,"affectedFeeds":["https://rss.example/leaked"],"savePath":"leaked path"
            }})),
            _ if path == format!("torrents/trackers?hash={A}") => Ok(json!([{
                "url":"https://leaked:leaked@tracker.example/leaked?leaked=leaked",
                "status":2,"msg":"leaked tracker message"
            }])),
            _ if path == format!("sync/torrentPeers?hash={A}&rid=0") => Ok(json!({
                "peers":{"one":{"ip":"192.0.2.1","client":"Simulated","port":1234}}
            })),
            _ if path == format!("torrents/files?hash={A}") => Ok(json!(
                (0..=PAGE)
                    .map(|i| json!({"name":format!("file{i}")}))
                    .collect::<Vec<_>>()
            )),
            _ => panic!("unexpected request {path}"),
        }
    }

    fn control(&mut self, api: Api, action: Action) -> Result<(), Failure> {
        assert!(api.stop_start());
        self.controls.push(action);
        Ok(())
    }

    fn limit(&mut self, path: &str, hash: &str, bytes: u32) -> Result<(), Failure> {
        self.limits.push((path.into(), hash.into(), bytes));
        Ok(())
    }
}

fn type_credentials(provider: &mut Downloads<Mock>, from: &str, endpoint: &str) {
    for (field, value) in [
        ("username", "leaked username"),
        ("password", "leaked password"),
    ] {
        let msg =
            from_json(&json!({"credential":field,"for_server":endpoint,"value":value,"caret":2}))
                .unwrap();
        assert!(provider.route(window(), from, &msg).is_none());
    }
}

fn downloads() -> Downloads<Mock> {
    let mut provider = Downloads {
        server: validate("https://configured.example"),
        drafts: BTreeMap::new(),
        writable: true,
        windows: BTreeMap::new(),
    };
    type_credentials(&mut provider, SHOWN, "https://configured.example");
    provider
}

fn window() -> Origin {
    Some(1).into()
}

fn message(mut body: Value) -> Data {
    body["request"] = json!("0123456789abcdef");
    from_json(&body).unwrap()
}

fn send(provider: &mut Downloads<Mock>, body: Value) -> Value {
    let result = provider.route(window(), SHOWN, &message(body)).unwrap();
    let reply = to_json(&result);
    assert!(!reply.to_string().contains("leaked"), "{reply}");
    reply
}

#[test]
fn address_is_one_origin_and_never_comes_from_a_message() {
    for invalid in [
        "http://remote.example",
        "http://localhost.attacker.example",
        "http://127.0.0.1@remote.example",
        "https://user:pw@remote.example",
        "https://remote.example?next=bad",
        "https://remote.example/other",
        "https://remote.example#secret",
        "file:///tmp/file",
        "https://localhost:65536",
        "http://localhost:0",
        "http://localhost:invalid",
    ] {
        assert!(validate(invalid).is_err(), "{invalid}");
    }
    for valid in [
        "http://localhost:8080",
        "http://127.0.0.1",
        "http://[::1]:8080",
        "https://example.org",
    ] {
        assert!(validate(valid).is_ok(), "{valid}");
    }
    let mut provider = downloads();
    for sender in [
        "window-1#shown",
        "downloads",
        "downloads#other",
        "downloads#shown/child#id",
        PRESENCE,
    ] {
        for action in [
            "describe",
            "connect",
            "refresh",
            "pause",
            "server",
            "reconnect",
        ] {
            assert!(
                provider
                    .route(window(), sender, &message(json!({"action":action})))
                    .is_none()
            );
        }
    }
    for name in [
        "url",
        "username",
        "password",
        "connection",
        "server",
        "remove",
        "add",
        "start",
        "hashes",
    ] {
        assert!(
            provider
                .route(
                    window(),
                    SHOWN,
                    &message(json!({"action":"connect",(name):"https://bad.example"}))
                )
                .is_none()
        );
    }
    let description = send(&mut provider, json!({"action":"describe"}));
    assert_eq!(description["server"], "https://configured.example");
    assert!(send(&mut provider, json!({"action":"refresh"}))["error"].is_string());
    assert!(provider.windows.is_empty());
}

#[test]
fn only_the_current_window_gets_results_and_local_queries_never_touch_the_network() {
    let mut provider = downloads();
    let first = send(&mut provider, json!({"action":"connect"}));
    assert_eq!(first["page"]["down"], "2.0 KiB/s");
    assert_eq!(first["page"]["rows"][0]["name"], "Alpha");
    assert_eq!(first["page"]["total"], 2);
    let other = provider
        .route(Some(2).into(), SHOWN, &message(json!({"action":"refresh"})))
        .unwrap();
    assert!(other.get("page").is_none());
    let sorted = send(&mut provider, json!({"action":"sort","value":"down"}));
    assert_eq!(sorted["page"]["rows"][0]["name"], "Beta");
    let filtered = send(
        &mut provider,
        json!({"action":"filter","value":"downloading"}),
    );
    assert_eq!(filtered["page"]["count"], 1);
    let hidden = send(&mut provider, json!({"action":"select","value":B}));
    assert!(hidden["error"].is_string());
    let searched = send(&mut provider, json!({"action":"query","value":"tag:linux"}));
    assert_eq!(searched["page"]["rows"][0]["id"], A);
    assert_eq!(provider.windows[&window()].client.reads, [
        "sync/maindata?rid=0"
    ]);
    provider.route(Some(2).into(), PRESENCE, &Data::from("disconnect"));
    assert!(provider.windows.contains_key(&window()));
    provider.route(window(), PRESENCE, &Data::from("disconnect"));
    assert!(provider.windows.is_empty());
}

#[test]
fn detail_routes_are_explicit_paged_and_exclude_raw_secrets() {
    let mut provider = downloads();
    send(&mut provider, json!({"action":"connect"}));
    let selected = send(&mut provider, json!({"action":"select","value":A}));
    assert_eq!(selected["page"]["selected"]["download"], "1.0 KiB/s");
    for (action, key, want) in [
        ("trackers", "host", "tracker.example"),
        ("peers", "address", "192.0.2.1:1234"),
        ("files", "name", "file0"),
    ] {
        let page = send(&mut provider, json!({"action":action,"hash":A}));
        assert_eq!(page["page"]["detail"]["rows"][0][key], want);
    }
    let next = send(&mut provider, json!({"action":"more"}));
    assert_eq!(
        next["page"]["detail"]["rows"][0]["name"],
        format!("file{PAGE}")
    );
    let settings = send(&mut provider, json!({"action":"server"}));
    assert_eq!(settings["page"]["detail"]["rows"][0][1], "4.0 KiB/s");
    let rules = send(&mut provider, json!({"action":"rules"}));
    assert_eq!(rules["page"]["detail"]["rows"][0]["feeds"], 1);
    let client = &provider.windows[&window()].client;
    assert!(client.controls.is_empty() && client.limits.is_empty());
}

#[test]
fn writes_require_a_writer_and_one_current_hash_no_wildcards_or_implicit_targets() {
    let mut provider = downloads();
    send(&mut provider, json!({"action":"connect"}));
    send(&mut provider, json!({"action":"select","value":A}));
    for bad in [
        json!({"action":"pause"}),
        json!({"action":"pause","hash":"all"}),
        json!({"action":"pause","hash":B}),
        json!({"action":"resume","hash":A}),
        json!({"action":"remove","hash":A}),
        json!({"action":"upload-limit","hash":A,"value":-1}),
        json!({"action":"download-limit","hash":A,"value":1.5}),
        json!({"action":"files","hash":"a&hash=all"}),
    ] {
        assert!(send(&mut provider, bad)["error"].is_string());
    }
    provider.writable = false;
    for action in ["pause", "upload-limit"] {
        assert!(
            send(&mut provider, json!({"action":action,"hash":A,"value":1}))["error"].is_string()
        );
    }
    let client = &provider.windows[&window()].client;
    assert!(client.controls.is_empty() && client.limits.is_empty());
    assert_eq!(client.reads, ["sync/maindata?rid=0"]);
    provider.writable = true;
    let paused = send(&mut provider, json!({"action":"pause","hash":A}));
    assert_eq!(paused["page"]["selected"]["control"], "resume");
    send(&mut provider, json!({"action":"resume","hash":A}));
    send(
        &mut provider,
        json!({"action":"download-limit","hash":A,"value":128}),
    );
    let client = &mut provider.windows.get_mut(&window()).unwrap().client;
    assert_eq!(client.controls, [
        Action::Stop(vec![A.into()]),
        Action::Start(vec![A.into()])
    ]);
    assert_eq!(client.limits, [(
        "torrents/setDownloadLimit".into(),
        A.into(),
        131072
    )]);
    client.fail = true;
    let failure = send(&mut provider, json!({"action":"pause","hash":A}));
    assert!(
        failure["error"]
            .as_str()
            .unwrap()
            .contains("Refresh failed")
    );
    assert!(send(&mut provider, json!({"action":"pause","hash":A}))["error"].is_string());
    assert_eq!(provider.windows[&window()].client.controls.len(), 3);
}

#[test]
fn private_manifest_sleeps_without_publishing_or_starting_riptide() {
    let settings = from_json(&json!({"private":true,"readers":[SHOWN],"writers":[SHOWN]})).unwrap();
    let host = Handle::new(
        "torrent",
        std::path::Path::new("."),
        settings,
        std::sync::Arc::new(|_| panic!("unexpected event")),
    );
    let mut provider = crate::native();
    provider.start(&host).unwrap();
    assert!(!provider.needs_tick());
    provider.tick(&host);
    for from in ["agent", "window-9#shown", "downloads"] {
        provider.receive(&host, from, message(json!({"action":"describe"})));
        provider.receive(&host, from, from_json(&json!({"reconnect":true})).unwrap());
    }
    for bad in [
        json!({"private":false}),
        json!({"private":true,"readers":["window-1#shown"]}),
    ] {
        assert!(Downloads::new(&from_json(&bad).unwrap()).is_err());
    }
}

#[test]
fn credentials_are_scoped_to_one_window_and_endpoint_and_dropped_on_leave() {
    let mut provider = downloads();
    let request = message(json!({"action":"connect"}));
    let other = provider.route(Some(2).into(), SHOWN, &request).unwrap();
    assert!(other.get("error").is_some());
    provider.route(window(), PRESENCE, &Data::from("disconnect"));
    type_credentials(
        &mut provider,
        "window-1#shown",
        "https://configured.example",
    );
    type_credentials(&mut provider, SHOWN, "https://wrong.example");
    assert!(provider.drafts.is_empty());
    assert!(send(&mut provider, json!({"action":"connect"}))["error"].is_string());
    type_credentials(&mut provider, SHOWN, "https://configured.example");
    assert!(provider.windows.is_empty());
    send(&mut provider, json!({"action":"connect"}));
    assert!(provider.drafts.is_empty());
    assert!(provider.windows.contains_key(&window()));
}

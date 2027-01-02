//! Signing in and typing keys, against a server on this computer.

use {
    crate::tests::{Harness, Native as _, Value, json, own, server},
    std::{
        collections::HashMap,
        io::{BufRead as _, BufReader, Read as _, Write as _},
        net::{TcpListener, TcpStream},
        thread,
        time::{Duration, Instant},
    },
};

struct Asked {
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut lines = BufReader::new(stream);
    let mut line = String::new();
    lines.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_owned();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        headers.insert(name.to_lowercase(), value.to_owned());
    }
    let length = (headers.get("content-length")).map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    lines.read_exact(&mut body).ok()?;
    Some(Asked {
        path,
        headers,
        body,
    })
}

/// An MCP server with one tool, that takes the token `granted`, and the
/// service that grants it. Answers with its address.
fn serve() -> String {
    serve_until_revoked(|_| {})
}

/// The same, which tells `revoked` each token it is asked to end.
fn serve_until_revoked(revoked: impl Fn(String) + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let origin = base.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Some(asked) = read(&stream) else {
                continue;
            };
            let mut extra = String::new();
            let (status, body) = match asked.path.as_str() {
                "/protected" => (
                    200,
                    json!({ "resource": format!("{origin}/mcp"), "authorization_servers": [origin] }),
                ),
                "/.well-known/oauth-authorization-server" => (
                    200,
                    json!({
                        "issuer": origin,
                        "authorization_endpoint": format!("{origin}/auth"),
                        "token_endpoint": format!("{origin}/token"),
                        "registration_endpoint": format!("{origin}/register"),
                        "revocation_endpoint": format!("{origin}/revoke"),
                    }),
                ),
                "/revoke" => {
                    revoked(String::from_utf8(asked.body.clone()).unwrap());
                    (200, json!({}))
                },
                "/register" => {
                    let app: Value = serde_json::from_slice(&asked.body).unwrap();
                    assert_eq!(app["client_name"], "Test");
                    (200, json!({ "client_id": "registered" }))
                },
                "/token" => (
                    200,
                    json!({ "access_token": "granted", "expires_in": 1200 }),
                ),
                _ if asked.headers.get("authorization").map(String::as_str)
                    == Some("Bearer granted") =>
                {
                    let message: Value = serde_json::from_slice(&asked.body).unwrap_or_default();
                    let result = match message["method"].as_str() {
                        Some("initialize") => json!({ "protocolVersion": "2025-06-18" }),
                        Some("tools/list") => {
                            json!({ "tools": [{ "name": "search", "inputSchema": { "type": "object" } }] })
                        },
                        _ => json!({}),
                    };
                    let status = if message.get("id").is_some() {
                        200
                    } else {
                        202
                    };
                    (
                        status,
                        json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }),
                    )
                },
                _ => {
                    extra = format!(
                        "WWW-Authenticate: Bearer resource_metadata=\"{origin}/protected\"\r\n"
                    );
                    (401, json!({}))
                },
            };
            let body = body.to_string();
            let _ = write!(
                &stream,
                "HTTP/1.1 {status} Said\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
        }
    });
    base
}

/// Where the browser goes back to once the user agreed, as its host and path.
fn back(url: &str) -> (String, String) {
    let query: HashMap<&str, &str> = (url.split_once('?').unwrap().1.split('&'))
        .filter_map(|pair| pair.split_once('='))
        .collect();
    // Every sign of the address is written as `%XX`.
    let mut parts = query["redirect_uri"].split('%');
    let mut back = parts.next().unwrap().to_owned();
    for part in parts {
        back.push(char::from(u8::from_str_radix(&part[..2], 16).unwrap()));
        back.push_str(&part[2..]);
    }
    let (host, path) = (back.strip_prefix("http://").unwrap())
        .split_once('/')
        .unwrap();
    let state = query["state"];
    (host.to_owned(), format!("{path}?state={state}&code=yes"))
}

/// What the browser does once the user agreed: goes back to the app.
fn agree(url: &str) -> String {
    let (host, path) = back(url);
    let mut stream = TcpStream::connect(&host).unwrap();
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut page = String::new();
    let _ = stream.read_to_string(&mut page);
    page
}

/// Ticks as the host does, until `done` with what is published.
fn until(harness: &mut Harness, what: &str, done: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        harness.provider.tick(&harness.host);
        let view = harness.published.lock().unwrap().last().cloned().unwrap();
        if done(&view) {
            return view;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{what}: {view}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn page(harness: &Harness, nth: usize) -> String {
    let started = Instant::now();
    loop {
        if let Some(url) = harness.opened.lock().unwrap().get(nth) {
            return url.clone();
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no page");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn the_user_signs_in_in_their_browser_and_out_without_sheprd() {
    let mut harness = Harness::new();
    let (tell, told) = std::sync::mpsc::channel();
    let base = serve_until_revoked(move |body| tell.send(body).unwrap());
    let add = json!({ "add": { "name": "issues", "url": format!("{base}/mcp") } });
    let added = harness.send("shell", add);
    let view = harness.send(
        "shell",
        json!({ "sign_in": "issues", "binding":server(&added,"issues")["binding"], "id": 1 }),
    );
    // Answered before the user is done.
    assert_eq!(harness.answer()["ok"], true);
    assert_eq!(server(&view, "issues")["state"], "signing_in");

    let url = page(&harness, 0);
    assert!(!view.to_string().contains("state="));
    let shown = agree(&url);
    assert!(shown.contains("return to Test."), "{shown}");
    assert!(!shown.to_lowercase().contains("sheprd"), "{shown}");
    let view = until(&mut harness, "signed in, its tools counted", |view| {
        server(view, "issues")["tools"] == 1
    });
    assert_eq!(server(&view, "issues")["state"], "ready");
    assert!(!view.to_string().contains("granted"));

    let view = harness.send("shell", json!({ "sign_out": "issues" }));
    assert_eq!(server(&view, "issues")["state"], "sign_in");
    // The service is told too, or a copy of the token would still work.
    let ended = told.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(ended.contains("token=granted"), "{ended}");

    // Removing it does the same.
    harness.send(
        "shell",
        json!({ "sign_in": "issues", "binding":server(&added,"issues")["binding"] }),
    );
    agree(&page(&harness, 1));
    until(&mut harness, "signed in again", |view| {
        server(view, "issues")["state"] == "ready"
    });
    let view = harness.send("shell", json!({ "remove": "issues" }));
    assert_eq!(view["servers"], json!([]));
    let ended = told.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(ended.contains("token=granted"), "{ended}");
}

#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn a_sign_in_is_cancelled_and_another_takes_its_place() {
    let mut harness = Harness::new();
    let base = serve();
    let add = json!({ "add": { "name": "issues", "url": format!("{base}/mcp") } });
    let added = harness.send("shell", add);
    harness.send(
        "shell",
        json!({ "sign_in": "issues", "binding":server(&added,"issues")["binding"] }),
    );
    page(&harness, 0);
    let pending = harness.send("shell", json!({}));
    let cancel = json!({ "cancel": true, "account": "issues", "binding":server(&pending,"issues")["binding"] });
    let view = harness.send("shell", cancel.clone());
    assert_eq!(harness.answer()["reply"], "issues");
    assert_eq!(server(&view, "issues")["state"], "sign_in");
    assert_eq!(server(&view, "issues")["problem"], Value::Null);
    harness.send("shell", json!({ "sign_in": true, "account": "issues", "binding":server(&added,"issues")["binding"] }));
    let view = harness.send("shell", cancel);
    assert_eq!(harness.answer()["ok"], false);
    assert_eq!(server(&view, "issues")["state"], "signing_in");
    agree(&page(&harness, 1));
    until(&mut harness, "signed in", |view| {
        server(view, "issues")["state"] == "ready"
    });
}

#[test]
fn a_sign_in_ends_with_its_provider() {
    let mut harness = Harness::new();
    let base = serve();
    let add = json!({ "add": { "name": "issues", "url": format!("{base}/mcp") } });
    let added = harness.send("shell", add);
    harness.send(
        "shell",
        json!({ "sign_in": "issues", "binding":server(&added,"issues")["binding"] }),
    );
    let (host, _) = back(&page(&harness, 0));
    drop(harness.provider);
    let started = Instant::now();
    while TcpStream::connect(&host).is_ok() {
        assert!(started.elapsed() < Duration::from_secs(20), "still waits");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn a_server_ready_while_others_are_asked_is_asked_too() {
    let mut harness = Harness::new();
    // Takes the question, and says nothing.
    let slow = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", slow.local_addr().unwrap());
    harness.send(
        "shell",
        json!({ "add": { "name": "slow", "url": url, "auth": "none" } }),
    );
    harness.send("shell", json!({ "look": true }));
    let (asked, _) = slow.accept().unwrap();
    let add = json!({ "name": "late", "url": format!("{}/mcp", serve()), "auth": "bearer" });
    let added = harness.send("shell", json!({ "add": add }));
    harness.send("shell", json!({ "account": "late", "binding":server(&added,"late")["binding"], "token": "granted" }));
    harness.send("shell", json!({ "look": true }));
    drop((asked, slow));
    until(&mut harness, "its tools counted", |view| {
        server(view, "late")["tools"] == 1
    });
}

/// Without another look at the page.
#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn the_tools_are_counted_once_a_key_is_typed_or_the_server_turned_on() {
    let mut harness = Harness::new();
    let url = format!("{}/mcp", serve());
    let add = json!({ "name": "typed", "url": url, "auth": "bearer" });
    let added = harness.send("shell", json!({ "add": add }));
    let view = harness.send("shell", json!({ "disable": "typed" }));
    assert_eq!(server(&view, "typed")["tools"], Value::Null);
    harness.send("shell", json!({ "account": "typed", "binding":server(&added,"typed")["binding"], "token": "granted" }));
    assert_eq!(harness.answer()["ok"], false);
    harness.send("shell", json!({ "enable": "typed" }));
    harness.send("shell", json!({ "account": "typed", "binding":server(&added,"typed")["binding"], "token": "granted" }));
    until(&mut harness, "counted once on", |view| {
        server(view, "typed")["tools"] == 1
    });

    let url = format!("{}/mcp", serve());
    let add = json!({ "name": "other", "url": url, "auth": "bearer" });
    let added = harness.send("shell", json!({ "add": add }));
    harness.send("shell", json!({ "account": "other", "binding":server(&added,"other")["binding"], "token": "granted" }));
    until(&mut harness, "counted once typed", |view| {
        server(view, "other")["tools"] == 1
    });

    // Identical upstream names on two HTTP servers stay independent.
    // The native list knows the names. Mods only get the count.
    use moonframe_connections::{Permission, Service as _, ToolAction};
    let service = harness.provider.servers(&harness.host);
    let access = |name: &str| {
        service
            .connections()
            .unwrap()
            .into_iter()
            .find(|row| row.id == name)
            .unwrap()
            .tools
            .unwrap()
    };
    let typed = access("typed");
    assert_eq!(typed.names.unwrap(), ["search"]);
    service
        .configure_tools(
            "typed",
            &typed.binding,
            ToolAction::Override("search".into(), Some(Permission::Deny)),
        )
        .unwrap();
    assert_eq!(
        access("typed").rules.unwrap().permission("search"),
        Permission::Deny
    );
    assert_eq!(
        access("other").rules.unwrap().permission("search"),
        Permission::Allow
    );
    let published = harness.send("shell", json!({}));
    assert!(!server(&published, "typed").to_string().contains("search"));
}

#[test]
fn why_a_sign_in_did_not_work_is_said() {
    let mut harness = Harness::new();
    // Nothing listens there.
    let add = json!({ "add": { "name": "gone", "url": "http://127.0.0.1:9/mcp" } });
    let added = harness.send("shell", add);
    harness.send(
        "shell",
        json!({ "sign_in": "gone", "binding":server(&added,"gone")["binding"] }),
    );
    let view = until(&mut harness, "a reason", |view| {
        server(view, "gone")["problem"].is_string()
    });
    assert_eq!(server(&view, "gone")["state"], "sign_in");
    assert!(harness.opened.lock().unwrap().is_empty());
}

#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn a_typed_key_is_kept_and_never_published() {
    let mut harness = Harness::new();
    for (name, auth) in [("token", "bearer"), ("key", "header")] {
        let add = json!({ "name": name, "url": "http://127.0.0.1:9/mcp", "auth": auth, "header": "X-Key" });
        let added = harness.send("shell", json!({ "add": add }));
        let view = harness.send(
            "shell",
            json!({ "account": name, "binding":server(&added,name)["binding"], "token": " " }),
        );
        assert_eq!(harness.answer()["ok"], false);
        assert_eq!(server(&view, name)["state"], "sign_in");
        let view = harness.send("shell", json!({ "account": name, "binding":server(&added,name)["binding"], "token": "typed-here" }));
        assert_eq!(harness.answer()["ok"], true, "{}", harness.answer());
        assert_eq!(server(&view, name)["state"], "ready");
        assert!(!view.to_string().contains("typed-here"));
    }
    let view = harness.send("window-1", json!({ "account": "key", "sign_out": true }));
    assert_eq!(server(&view, "key")["state"], "ready", "no manager");
}

#[test]
#[cfg_attr(windows, ignore = "would write to the user's Credential Manager")]
fn a_stale_form_cannot_send_a_key_to_a_replacement_server() {
    let mut harness = Harness::new();
    let add = |url: &str| json!({"add":{"name":"issues","url":url,"auth":"bearer"}});
    let first = harness.send("shell", add("https://ISSUES.example.org:8443/private"));
    let row = server(&first, "issues");
    assert_eq!(row["target"], "https://issues.example.org:8443");
    let binding = row["binding"].as_str().unwrap();
    let submit = json!({"account":"issues","binding":binding,"token":"typed-here"});
    // Even changing just the path of the original record changes its binding.
    harness
        .provider
        .config
        .edit(|settings| {
            let old = settings.find("issues")?.clone();
            let mut next = old.clone();
            next.server.url = Some("https://issues.example.org:8443/other".into());
            settings.put(Some(&old), next)
        })
        .unwrap();
    let view = harness.send("shell", submit.clone());
    assert_eq!(harness.answer()["ok"], false);
    assert_eq!(server(&view, "issues")["state"], "sign_in");
    harness.send("shell", json!({"remove":"issues"}));
    let new = harness.send("shell", add("http://127.0.0.1:9/mcp"));
    let new_binding = &server(&new, "issues")["binding"];
    assert_ne!(new_binding, binding);
    let view = harness.send("shell", submit);
    assert_eq!(harness.answer()["ok"], false);
    assert_eq!(server(&view, "issues")["state"], "sign_in");
    assert!(harness.provider.config.all_signed_in().unwrap().is_empty());
    let view = harness.send(
        "shell",
        json!({"account":"issues","binding":new_binding,"token":"fresh"}),
    );
    assert_eq!(harness.answer()["ok"], true);
    assert_eq!(server(&view, "issues")["state"], "ready");
}

#[test]
fn a_keyring_that_cannot_be_used_is_said_without_sheprds_settings() {
    use herdr_credentials::Error as Kept;
    for error in [Kept::Policy, Kept::Unsupported, Kept::Permissions] {
        let said = own::told(&error.into());
        assert!(said.contains("sign-ins are kept"), "{said}");
        for word in ["github", "gh_token", "allow_plaintext"] {
            assert!(!said.to_lowercase().contains(word), "{said}");
        }
    }
}

/// One that stays as long as the browser it started is not waited for.
#[cfg(unix)]
#[test]
fn an_opener_that_stays_holds_nothing_and_one_that_fails_says_so() {
    use {crate::sign_in::open, std::process::Command};
    let sh = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    };
    let started = Instant::now();
    assert_eq!(open(sh("sleep 30"), Duration::from_millis(100)), Ok(()));
    assert!(started.elapsed() < Duration::from_secs(20));
    let patience = Duration::from_secs(20);
    assert_eq!(open(sh("exit 0"), patience), Ok(()));
    assert!(open(sh("exit 3"), patience).is_err());
    assert!(open(Command::new("/nowhere/opener"), patience).is_err());
}

#[test]
fn only_a_web_page_is_opened() {
    for url in [
        "file:///etc/passwd",
        "https://a.dev/ --flag",
        "https://a.dev/\"x",
    ] {
        assert!(crate::sign_in::browser(url).is_err(), "{url}");
    }
}

#[test]
fn browser_start_requires_the_reviewed_enabled_record() {
    let mut harness = Harness::new();
    let add = json!({"add": {"name":"issues","url":"http://127.0.0.1:9/mcp"},"id":1});
    let view = harness.send("shell", add.clone());
    let binding = &server(&view, "issues")["binding"];
    assert_eq!(harness.answer()["binding"], *binding);
    let start = json!({"account":"issues","sign_in":true,"binding":binding});
    harness.send("shell", json!({"account":"issues","sign_in":true}));
    assert_eq!(harness.answer()["ok"], false);
    harness.send("shell", json!({"disable":"issues"}));
    harness.send("shell", start.clone());
    assert_eq!(harness.answer()["ok"], false);
    harness.send("shell", json!({"remove":"issues"}));
    harness.send("shell", add);
    harness.send("shell", start);
    assert_eq!(harness.answer()["ok"], false);
    assert!(harness.provider.signs.stages().is_empty());
}

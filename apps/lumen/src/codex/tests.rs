use {
    super::*,
    std::sync::mpsc::sync_channel,
    tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    },
};

pub(super) async fn reply(listener: &TcpListener, path: &str, status: &str, data: Value) -> String {
    let (stream, _) = listener.accept().await.unwrap();
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    assert_eq!(line, format!("POST {path} HTTP/1.1\r\n"));
    let mut len = None;
    loop {
        line.clear();
        assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let header = line.to_lowercase();
        assert!(!header.starts_with("authorization:"));
        if let Some(size) = header.strip_prefix("content-length:") {
            len = Some(size.trim().parse().unwrap());
        }
    }
    let mut body = vec![0; len.unwrap()];
    stream.read_exact(&mut body).await.unwrap();
    let response = format!("HTTP/1.0 {status}\r\nContent-Type: application/json\r\n\r\n{data}");
    stream.write_all(response.as_bytes()).await.unwrap();
    String::from_utf8(body).unwrap()
}

#[tokio::test]
async fn pending_then_approval_opens_fresh_tool_free_chat() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", server.local_addr().unwrap());
    let fixture = async {
        let request = reply(
            &server,
            "/api/accounts/deviceauth/usercode",
            "200 OK",
            json!({"device_auth_id":"private","user_code":"TEST-ONLY","interval":"1"}),
        )
        .await;
        let client = OAuthClient::defaults("openai-codex").unwrap().client_id;
        assert_eq!(
            serde_json::from_str::<Value>(&request).unwrap(),
            json!({"client_id":client})
        );
        for (status, data) in [
            ("403 Forbidden", json!({})),
            (
                "200 OK",
                json!({"authorization_code":"ok","code_verifier":"a+b"}),
            ),
        ] {
            let request = reply(&server, "/api/accounts/deviceauth/token", status, data).await;
            assert_eq!(
                serde_json::from_str::<Value>(&request).unwrap(),
                json!({"user_code":"TEST-ONLY","device_auth_id":"private"})
            );
        }
        let form = reply(
            &server,
            "/oauth/token",
            "200 OK",
            json!({"account_id":"fixture","access_token":"test-only"}),
        )
        .await;
        let form: std::collections::HashMap<_, _> =
            url::form_urlencoded::parse(form.as_bytes()).collect();
        assert_eq!(form["code_verifier"], "a+b");
        assert_eq!(form["code"], "ok");
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(
            form["redirect_uri"],
            "https://auth.openai.com/deviceauth/callback"
        );
        assert_eq!(form["client_id"], client);
    };
    let client = client().unwrap();
    let login = authorize(&client, &issuer, |code| {
        assert_eq!(code, "TEST-ONLY");
        true
    });
    let (tokens, ()) = timeout(Duration::from_secs(8), async {
        tokio::join!(login, fixture)
    })
    .await
    .unwrap();
    let endpoint = account(client, &tokens.unwrap()).unwrap();
    let stop = CancellationToken::new();
    let mut app = Preview {
        draft: "unsent preview".into(),
        codex: Some(Login {
            stage: Stage::Waiting("TEST-ONLY".into()),
            _cancel: stop.clone().drop_guard(),
        }),
        ..Preview::default()
    };
    let event = Event {
        stop,
        update: Update::Finished(Ok(Box::new(endpoint))),
    };
    let (tx, _rx) = sync_channel(1);
    assert!(event.apply(&mut app, &tx, (40, 13)));
    assert!(app.codex.is_none() && app.draft.is_empty());
    let chat = app.live.unwrap();
    assert_eq!(chat.destination, "https://chatgpt.com");
    assert_eq!(chat.access, "No files");
    assert!(chat.is_empty());
}

#[tokio::test]
async fn invalid_codes_and_redirects_never_reach_the_terminal() {
    for (status, expected) in [("200 OK", INVALID), ("302 Found", DENIED)] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", server.local_addr().unwrap());
        let fixture = reply(
            &server,
            "/api/accounts/deviceauth/usercode",
            status,
            json!({"device_auth_id":"secret","user_code":"\u{1b}[2J","interval":5}),
        );
        let client = client().unwrap();
        let (result, _) = tokio::join!(
            authorize(&client, &issuer, |_| panic!("unexpected code")),
            fixture
        );
        assert_eq!(result.err(), Some(expected));
    }
}

#[test]
fn escape_cancels_and_queued_codes_cannot_replace_a_new_attempt() {
    use ratatui::crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
    let mut app = Preview::default();
    app.show(Some(crate::Menu::Login));
    app.choose();
    let attempt = |stop: CancellationToken| Login {
        stage: Stage::Requesting,
        _cancel: stop.drop_guard(),
    };
    let stop = CancellationToken::new();
    app.codex = Some(attempt(stop.clone()));
    let (tx, rx) = sync_channel(2);
    for key in [
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        tx.try_send(Message::Input(Ok(Input::Key(key)))).unwrap();
    }
    crate::run(&mut app, rx, tx.clone(), None, (40, 13), |_| Ok(())).unwrap();
    assert!(app.codex.is_none() && stop.is_cancelled());
    app.codex = Some(attempt(CancellationToken::new()));
    let stale = Event {
        stop,
        update: Update::Waiting("STALE".into()),
    };
    assert!(!stale.apply(&mut app, &tx, (40, 13)));
    assert!(matches!(app.codex.unwrap().stage, Stage::Requesting));
}

#[test]
fn codex_chat_selects_a_visible_model_and_preserves_history_across_switches() {
    use {
        ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
        std::{
            io::{BufRead, Read, Write},
            time::Duration,
        },
    };
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/backend-api/codex", server.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        for i in 0..4 {
            let (socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = std::io::BufReader::new(socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
            }
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains("chatgpt-account-id: fixture-account"));
            assert!(headers.contains("authorization: bearer fixture-token"));
            if i < 2 {
                assert!(headers.starts_with("get /backend-api/codex/models?client_version="));
                let models = if i == 0 {
                    json!({"models":[]})
                } else {
                    json!({"models":[{"slug":"hidden","priority":1,"visibility":"hide"},
                        {"slug":"second","priority":3,"visibility":"list"},
                        {"slug":"first","priority":2,"visibility":"list"}]})
                };
                write!(
                    reader.get_mut(),
                    "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{models}"
                )
                .unwrap();
                continue;
            }
            assert!(headers.starts_with("post /backend-api/codex/responses "));
            let len = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                request["model"],
                if i == 2 {
                    "first"
                } else {
                    "second"
                }
            );
            assert!(!request.to_string().contains("/model"));
            assert!(request.to_string().contains("hello"));
            if i == 3 {
                assert!(request.to_string().contains("follow up"));
                assert!(request.to_string().contains("answer"));
            }
            let item = json!({"type":"message","id":"msg_1","role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"answer","annotations":[]}]});
            let events = [
                json!({"type":"response.output_text.delta","delta":"answer","output_index":0,"content_index":0}),
                json!({"type":"response.output_item.done","item":item,"output_index":0}),
                json!({"type":"response.completed","response":{"status":"completed","output":[item]}}),
            ];
            let socket = reader.get_mut();
            write!(
                socket,
                "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
            )
            .unwrap();
            for event in events {
                write!(
                    socket,
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                )
                .unwrap();
            }
        }
    });
    let (tx, rx) = sync_channel(8);
    let client = Client::builder().no_proxy().build().unwrap();
    let mut chat = Chat::codex(
        Account::new(client, &base, "fixture-account", "fixture-token").unwrap(),
        tx,
    );
    let receive = || {
        let Message::Live(event) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!()
        };
        if let crate::live::Event::Finished(Err(err)) = &event {
            panic!("{err}")
        }
        event
    };
    chat.receive(receive(), true); // Ready starts discovery
    chat.receive(receive(), true); // Empty catalog
    assert!(chat.models.current().is_none());
    let mut prompt = String::from("hello");
    // Enter retries discovery in the picker without sending the draft.
    assert!(chat.submit(&mut prompt));
    assert!(chat.models.picker.is_some() && chat.models.loading());
    assert!(!chat.busy());
    assert_eq!(prompt, "hello");
    chat.receive(receive(), true);
    assert_eq!(chat.models.current(), Some("first"));
    assert!(chat.models.filtered().eq(["first", "second"]));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    chat.model_key(key(KeyCode::Esc));
    for mut draft in [prompt, String::from("follow up")] {
        if draft == "follow up" {
            assert!(chat.submit(&mut "/model".into()));
            chat.model_key(key(KeyCode::Down));
            chat.model_key(key(KeyCode::Enter));
            assert_eq!(chat.models.current(), Some("second"));
        }
        assert!(chat.submit(&mut draft));
        while chat.busy() {
            chat.receive(receive(), true);
        }
    }
    fixture.join().unwrap();
}

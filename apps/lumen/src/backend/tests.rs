use {
    super::*,
    serde_json::json,
    tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::Notify,
    },
};

#[tokio::test]
async fn cancel_during_backpressure_skips_buffered_create_and_preserves_history() {
    let dir = tempfile::tempdir().unwrap();
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut session = Session::open(Config {
        base: format!("http://{}/v1", server.local_addr().unwrap()),
        model: "gpt-5.4".into(),
        workspace: Some(dir.path().into()),
        create: true,
    })
    .unwrap();
    session.history.commit(
        "gpt-5.4",
        vec![ChatMessage::user("first"), ChatMessage::assistant("done")],
        Compaction::default(),
    );
    let expected = session.history.request("gpt-5.4", "next".into());
    let stop = CancellationToken::new();
    let stalled = Notify::new();
    let turn = session.turn("cancel".into(), stop.clone(), |_| {
        stalled.notify_one();
        std::future::pending()
    });
    let provider = async {
        let (mut socket, _) = server.accept().await.unwrap();
        let mut buf = [0; 8192];
        assert_ne!(socket.read(&mut buf).await.unwrap(), 0);
        let call = json!({"type":"function_call", "name":"write_file","id":"fc_1","call_id":"call_1",
                          "arguments":r#"{"path":"out","content":"no"}"#,"status":"completed"});
        let events = [
            json!({"type":"response.output_text.delta","delta":"starting","output_index":0,"content_index":0}),
            json!({"type":"response.output_item.done","item":call,"output_index":0}),
            json!({"type":"response.completed","response":{"status":"completed","output":[call]}}),
        ];
        let mut response = "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n".to_owned();
        for event in events {
            response.push_str(&format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            ));
        }
        socket.write_all(response.as_bytes()).await.unwrap();
        stalled.notified().await;
        stop.cancel();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(turn, provider)
    })
    .await
    .expect("cancellation must interrupt a blocked send");
    assert!(matches!(
        result.unwrap_err().downcast_ref::<moonkit_harness::Error>(),
        Some(moonkit_harness::Error::Cancelled)
    ));
    assert!(!dir.path().join("out").exists());
    assert_eq!(session.history.request("gpt-5.4", "next".into()), expected);
}

#[tokio::test]
async fn panel_calls_update_the_display_in_model_order_without_a_workspace() {
    // Moonkit asks for more when a very short answer follows several tools.
    const ANSWER: &str = "The plan is in the pane. I replaced its first draft, and the progress row still needs a total before it can be shown there.";
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut session = Session::open(Config {
        base: format!("http://{}/v1", server.local_addr().unwrap()),
        model: "gpt-5.4".into(),
        workspace: None,
        create: false,
    })
    .unwrap();
    assert!(
        session.schemas.is_empty(),
        "headless requests stay the same"
    );
    for _ in 0..2 {
        session.enable_pane();
        session.enable_report();
    }
    let names: Vec<_> = (session.schemas.iter())
        .map(|schema| schema["function"]["name"].as_str())
        .collect();
    assert_eq!(names, [Some(pane::TOOL), Some(report_tool::TOOL)]);
    let updates = Mutex::new(vec![]);
    let turn = session.turn("plan".into(), CancellationToken::new(), |update| {
        updates.lock().unwrap().push(update);
        std::future::ready(Ok(()))
    });
    let call = |n: usize, args: Value| {
        let name = if args["kind"].is_string() {
            report_tool::TOOL
        } else {
            pane::TOOL
        };
        json!({"type":"function_call","name":name,"id":format!("fc_{n}"),
               "call_id":format!("call_{n}"),"arguments":args.to_string(),"status":"completed"})
    };
    let row = |text: &str| json!([{"kind":"text","text":text}]);
    let calls = [
        call(0, json!({"id":"a","title":"A","rows":row("first")})),
        call(1, json!({"id":"a","title":"A","rows":row("second")})),
        call(
            2,
            json!({"id":"a","title":"A","rows":[{"kind":"progress"}]}),
        ),
        call(3, json!({"kind":"bug","text":"It flickers"})),
    ];
    let provider = async {
        let mut requests = vec![];
        for round in 0..2 {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut data = vec![];
            let mut buf = [0; 8192];
            loop {
                let read = socket.read(&mut buf).await.unwrap();
                data.extend_from_slice(&buf[..read]);
                let text = String::from_utf8_lossy(&data);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head.lines().find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("content-length: ")?
                        .parse()
                        .ok()
                });
                if read == 0 || length.is_some_and(|n: usize| body.len() >= n) {
                    requests.push(body.to_owned());
                    break;
                }
            }
            let output = if round == 0 {
                calls.to_vec()
            } else {
                vec![json!({"type":"message","role":"assistant",
                            "content":[{"type":"output_text","text":ANSWER,"annotations":[]}]})]
            };
            let mut events: Vec<_> = if round == 0 {
                output
                    .iter()
                    .enumerate()
                    .map(|(i, item)| json!({"type":"response.output_item.done","item":item,"output_index":i}))
                    .collect()
            } else {
                vec![
                    json!({"type":"response.output_text.delta","delta":ANSWER,"output_index":0,"content_index":0}),
                ]
            };
            events.push(json!({"type":"response.completed","response":{"status":"completed","output":output}}));
            let mut reply = "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n".to_owned();
            for event in events {
                reply.push_str(&format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                ));
            }
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        requests
    };
    let turn = async { assert_eq!(turn.await.unwrap(), ANSWER) };
    let ((), requests) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(turn, provider)
    })
    .await
    .expect("the turn must finish");
    assert!(
        requests[1].contains("progress needs done"),
        "{}",
        requests[1]
    );
    let updates = updates.into_inner().unwrap();
    let section = |text| Section::parse(&json!({"id":"a","title":"A","rows":row(text)})).unwrap();
    assert!(matches!(&updates[0], Update::Panel(s) if *s == section("first")));
    assert!(matches!(&updates[1], Update::Panel(s) if *s == section("second")));
    assert!(matches!(&updates[2], Update::Tool {
        status: ToolStatus::Failed(_),
        ..
    }));
    assert!(matches!(&updates[3], Update::Report(draft) if draft.text == "It flickers"));
    assert!(requests[1].contains("Draft saved, not sent"));
    assert!(matches!(&updates[4], Update::Delta { text } if text == ANSWER));
}

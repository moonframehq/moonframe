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
        vec![ChatMessage::user("first"), ChatMessage::assistant("done")],
        Compaction::default(),
    );
    let expected = session.history.request("next".into());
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
    assert_eq!(session.history.request("next".into()), expected);
}

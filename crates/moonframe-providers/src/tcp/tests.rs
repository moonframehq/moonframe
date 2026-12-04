use {super::*, std::net::TcpListener};

fn call(client: &mut Client, method: &str, args: Value) -> Result<Value, String> {
    client
        .call(method, &args.to_string())
        .map(|text| serde_json::from_str(&text).unwrap())
}

fn next(rx: &mpsc::Receiver<Message>, client: &Client) -> Value {
    let message = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let text = crate::json::json(&message.data).to_string();
    client.taken(text.len());
    serde_json::from_str(&text).unwrap()
}

fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

fn no_local_interfaces() -> Result<Vec<IpAddr>, String> {
    Ok(Vec::new())
}

#[test]
fn raw_and_line_tcp_echo_work_over_local_socket() {
    let port = echo_server();
    let (tx, rx) = mpsc::channel();
    let mut client = Client::new(
        "test",
        TcpAccess {
            hosts: vec!["127.0.0.1".to_owned()],
            ports: vec![port],
            local: true,
            plaintext: false,
        },
        tx,
        Arc::default(),
    );

    let opened = call(
        &mut client,
        "connect",
        json!({ "host": "127.0.0.1", "port": port, "tls": false, "tag": "raw" }),
    )
    .unwrap();
    let id = opened["id"].as_u64().unwrap();
    assert_eq!(next(&rx, &client)["tcp"]["event"], "open");

    assert!(
        call(&mut client, "send", json!({ "id": id, "text": "" })).is_err(),
        "empty send must be refused"
    );
    call(&mut client, "send", json!({ "id": id, "text": "hello" })).unwrap();
    let reply = next(&rx, &client);
    assert_eq!(reply["tcp"]["event"], "data");
    assert_eq!(reply["tcp"]["tag"], "raw");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(reply["tcp"]["base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, b"hello");

    let closed = call(&mut client, "close", json!({ "id": id })).unwrap();
    assert_eq!(closed["closed"], true);

    // Line mode
    let opened = call(
        &mut client,
        "connect",
        json!({ "host": "127.0.0.1", "port": port, "tls": false, "lines": true }),
    )
    .unwrap();
    let id2 = opened["id"].as_u64().unwrap();
    assert_eq!(next(&rx, &client)["tcp"]["event"], "open");
    call(
        &mut client,
        "send",
        json!({ "id": id2, "text": "one\r\ntwo\n" }),
    )
    .unwrap();
    assert_eq!(next(&rx, &client)["tcp"]["line"], "one");
    assert_eq!(next(&rx, &client)["tcp"]["line"], "two");
    call(&mut client, "close", json!({ "id": id2 })).unwrap();
}

#[test]
fn policy_refuses_unlisted_host_port_private_and_public_plaintext() {
    let port = echo_server();
    let (tx, rx) = mpsc::channel();
    let mut client = Client::with_reach(
        Reach {
            provider: "test".to_owned(),
            access: TcpAccess {
                hosts: vec!["127.0.0.1".to_owned(), "pub.example.org".to_owned()],
                ports: vec![port],
                local: false,
                plaintext: false,
            },
            public: moonframe_core::public_address,
            local_interfaces: no_local_interfaces,
            lookups: Arc::default(),
            names: BTreeMap::from([("pub.example.org".to_owned(), vec![IpAddr::from([
                93, 184, 216, 34,
            ])])]),
        },
        tx,
        Arc::default(),
    );

    // Unlisted host
    assert!(
        call(
            &mut client,
            "connect",
            json!({ "host": "other.example.org", "port": port })
        )
        .is_err()
    );
    // Unlisted port
    assert!(
        call(
            &mut client,
            "connect",
            json!({ "host": "127.0.0.1", "port": port + 1 })
        )
        .is_err()
    );
    // Local refused without local = true
    call(
        &mut client,
        "connect",
        json!({ "host": "127.0.0.1", "port": port, "tls": false }),
    )
    .unwrap();
    let err = next(&rx, &client);
    assert!(
        err["tcp"]["error"]
            .as_str()
            .unwrap()
            .contains("local = true"),
        "{err}"
    );
    // Public plaintext refused without plaintext = true
    call(
        &mut client,
        "connect",
        json!({ "host": "pub.example.org", "port": port, "tls": false }),
    )
    .unwrap();
    let err = next(&rx, &client);
    assert!(
        err["tcp"]["error"]
            .as_str()
            .unwrap()
            .contains("plaintext = true"),
        "{err}"
    );
}

#[test]
fn policy_refuses_own_machine_public_ipv4_and_global_ipv6_without_local() {
    fn fake_own_interfaces() -> Result<Vec<IpAddr>, String> {
        Ok(vec![
            IpAddr::from([93, 184, 216, 34]),
            "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap(),
        ])
    }

    // Real interface enumeration must succeed on this host.
    assert!(local_interface_addresses().is_ok());

    let (tx, rx) = mpsc::channel();
    let mut client = Client::with_reach(
        Reach {
            provider: "test".to_owned(),
            access: TcpAccess {
                hosts: vec![
                    "own-v4.example.org".to_owned(),
                    "own-mapped.example.org".to_owned(),
                    "own-v6.example.org".to_owned(),
                ],
                ports: vec![443],
                local: false,
                plaintext: true,
            },
            public: moonframe_core::public_address,
            local_interfaces: fake_own_interfaces,
            lookups: Arc::default(),
            names: BTreeMap::from([
                ("own-v4.example.org".to_owned(), vec![IpAddr::from([
                    93, 184, 216, 34,
                ])]),
                ("own-mapped.example.org".to_owned(), vec![
                    "::ffff:93.184.216.34".parse().unwrap(),
                ]),
                ("own-v6.example.org".to_owned(), vec![
                    "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap(),
                ]),
            ]),
        },
        tx,
        Arc::default(),
    );

    for host in [
        "own-v4.example.org",
        "own-mapped.example.org",
        "own-v6.example.org",
    ] {
        call(
            &mut client,
            "connect",
            json!({ "host": host, "port": 443, "tls": false }),
        )
        .unwrap();
        let err = next(&rx, &client);
        assert!(
            err["tcp"]["error"]
                .as_str()
                .unwrap()
                .contains("local = true"),
            "expected local = true refusal for own interface host {host}, got {err}"
        );
    }
}

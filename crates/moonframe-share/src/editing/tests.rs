//! The real Sheprd QUIC relay on loopback, with independent client
//! connections and a real shared provider writing to a temporary profile.

use {
    crate::{
        Relay,
        editing::{
            Client, Edit, Error, Guest, Host, Offer, Outcome, Server, open,
            wire::{REQUEST, Request},
        },
    },
    moonframe_providers::{Event, Handle, Native, from_json, to_json},
    moonframe_sync::provider::{editing::Invitations, native_with_editing},
    secrecy::ExposeSecret,
    serde_json::{Value, json},
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    sheprd_share::gateway::io,
    sheprd_tunnel::Keys,
    std::{net::SocketAddr, sync::Arc, time::Duration},
    tokio::{sync::watch, time::timeout},
};

const WAIT: Duration = Duration::from_secs(5);
const TTL: Duration = Duration::from_secs(60);

struct Room {
    addr: SocketAddr,
    relay: Relay,
    provider: Box<dyn Native>,
    host: Handle,
    current: watch::Receiver<Value>,
    invites: Invitations,
    listener: tokio::sync::OnceCell<Server>,
    server: tokio::task::AbortHandle,
    _dir: tempfile::TempDir,
}

impl Drop for Room {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Room {
    fn new() -> Self {
        let (socket, info) =
            sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
        let addr = socket.local_addr().unwrap();
        let relay = Relay {
            endpoint: Endpoint::parse("https://example.org").unwrap(),
            pin: decode_pin(&info.pin).unwrap(),
        };
        let (_, hub) = sheprd_relay::app(&sheprd_relay::Options::default(), Some(info)).unwrap();
        let server = tokio::spawn(sheprd_relay::quic::run(socket, hub)).abort_handle();
        let dir = tempfile::tempdir().unwrap();
        let (tx, current) = watch::channel(Value::Null);
        let host = Handle::new(
            "shared",
            dir.path(),
            from_json(&json!({"managers":["shell"]})).unwrap(),
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    tx.send_replace(to_json(&data));
                }
            }),
        );
        let (mut provider, invites) = native_with_editing(dir.path().join("docs"));
        provider.start(&host).unwrap();
        let mut room = Self {
            addr,
            relay,
            provider,
            host,
            current,
            invites,
            listener: tokio::sync::OnceCell::new(),
            server,
            _dir: dir,
        };
        room.tell(json!({"doc":"plan","set":["old"],"value":"deleted secret"}));
        room.tell(json!({"doc":"plan","remove":["old"]}));
        room.tell(json!({"doc":"private","set":["secret"],"value":"unshared"}));
        room.tell(json!({"doc":"plan","set":["stops"],"value":[{"name":"Porto"},{"name":"Lima"}]}));
        room
    }

    fn tell(&mut self, msg: Value) {
        self.provider
            .receive(&self.host, "window-7#shown", from_json(&msg).unwrap());
    }

    async fn invite(&self) -> Host {
        let server = self
            .listener
            .get_or_init(|| async {
                let conn = client::connect(self.addr, self.relay.pin).await.unwrap();
                Server::start(self.relay.endpoint.clone(), conn)
                    .await
                    .unwrap()
            })
            .await;
        server
            .invite(&self.invites, "window-7", "plan", TTL)
            .await
            .unwrap()
    }

    fn offer(&self, host: &Host) -> Offer {
        Offer::decode(
            host.invitation().expose_secret(),
            std::slice::from_ref(&self.relay),
        )
        .unwrap()
        .0
    }

    async fn dial(&self, offer: Offer) -> Result<Guest, Error> {
        let conn = client::connect(self.addr, self.relay.pin).await?;
        timeout(WAIT, Guest::dial(offer, &conn))
            .await
            .expect("admission stalled")
    }
}

fn set(key: &str, value: Value) -> Edit {
    Edit::Set {
        path: vec![json!(key)],
        value,
    }
}

#[tokio::test]
async fn two_guests_edit_and_receive_owner_changes_over_encrypted_routes() {
    let mut room = Room::new();
    let first = room.invite().await;
    let second = room.invite().await;
    let mut a = room.dial(room.offer(&first)).await.unwrap();
    let mut b = room.dial(room.offer(&second)).await.unwrap();
    assert_eq!(a.value(), b.value());
    assert_eq!(a.value().as_object().unwrap().len(), 1);
    assert_eq!(a.value()["stops"][0]["name"], "Porto");
    let porto = a.value()["stops"][0]["_id"].clone();
    let prior = a.revision();
    room.tell(json!({"doc":"plan","move":["stops"],"from":1,"to":2}));
    timeout(WAIT, a.changed()).await.unwrap().unwrap();
    timeout(WAIT, b.changed()).await.unwrap().unwrap();
    assert_eq!(
        a.edit(prior, Edit::Remove {
            path: vec![json!("stops"), json!(1)]
        })
        .await
        .unwrap(),
        Outcome::Stale
    );
    assert_eq!(a.value()["stops"][0]["name"], "Lima");
    assert_eq!(
        a.edit(a.revision(), Edit::Set {
            path: vec![porto, json!("done")],
            value: json!(true)
        })
        .await
        .unwrap(),
        Outcome::Applied
    );
    timeout(WAIT, b.changed()).await.unwrap().unwrap();
    assert_eq!(b.value()["stops"][1]["done"], true);
    assert_eq!(
        b.edit(b.revision(), Edit::Insert {
            path: vec![json!("stops")],
            at: None,
            value: json!({"name":"Oslo"})
        })
        .await
        .unwrap(),
        Outcome::Applied
    );
    timeout(WAIT, a.changed()).await.unwrap().unwrap();
    assert_eq!(a.value(), b.value());
    assert_eq!(a.value()["stops"][2]["name"], "Oslo");
    timeout(
        WAIT,
        room.current
            .wait_for(|v| v["window-7"]["plan"] == *a.value()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        room.current.borrow()["window-7"]["private"]["secret"],
        "unshared"
    );
    drop(first);
    assert!(timeout(WAIT, a.changed()).await.unwrap().is_err());
    assert_eq!(
        b.edit(b.revision(), set("city", json!("Rome")))
            .await
            .unwrap(),
        Outcome::Applied
    );
    room.provider.receive(
        &room.host,
        "shell",
        from_json(&json!({"forget":"window-7"})).unwrap(),
    );
    assert!(timeout(WAIT, b.changed()).await.unwrap().is_err());
}

#[tokio::test]
async fn dial_credentials_alone_are_insufficient_and_an_invitation_is_single_use() {
    let room = Room::new();
    let host = room.invite().await;
    let text = host.invitation().expose_secret();
    assert!(Offer::decode(text, &Relay::public()).is_err());
    assert!(
        Offer::decode(
            "https://example.org/share/#v0",
            std::slice::from_ref(&room.relay)
        )
        .is_err()
    );
    assert_eq!(
        crate::text::public(text.to_owned()),
        "simple://edit/v1/share/[redacted]"
    );
    let mut wrong = room.offer(&host);
    wrong.guest = Keys::generate().unwrap();
    assert!(room.dial(wrong).await.is_err());
    let mut guest = room.dial(room.offer(&host)).await.unwrap();
    assert!(room.dial(room.offer(&host)).await.is_err());
    assert_eq!(
        guest
            .edit(guest.revision(), set("city", json!("Kyoto")))
            .await
            .unwrap(),
        Outcome::Applied
    );
    drop(host);
    assert!(timeout(WAIT, guest.changed()).await.unwrap().is_err());
}

#[tokio::test]
async fn an_out_of_scope_request_closes_the_stream_without_changing_the_document() {
    let room = Room::new();
    let host = room.invite().await;
    let mut guest = room.dial(room.offer(&host)).await.unwrap();
    let invalid = br#"{"revision":1,"edit":{"op":"set","doc":"private","path":["secret"],"value":"changed"}}"#;
    assert!(serde_json::from_slice::<Request>(invalid).is_err());
    io::write(&mut guest.tunnel.as_mut().unwrap().io, invalid, REQUEST)
        .await
        .unwrap();
    assert!(timeout(WAIT, guest.changed()).await.unwrap().is_err());
    // Order this read after any attempted write on the sync thread.
    let (_owner, private) = open(&room.invites, "window-7", "private", TTL)
        .await
        .unwrap();
    assert_eq!(to_json(&private.value().unwrap())["secret"], "unshared");
}

#[tokio::test]
async fn no_route_for_missing_documents_or_invalid_lifetimes() {
    let mut room = Room::new();
    room.tell(json!({"doc":"oversized","set":["pad"],"value":"\u{0001}".repeat(350_000)}));
    assert!(
        open(&room.invites, "window-7", "missing", TTL)
            .await
            .is_err()
    );
    assert!(
        open(&room.invites, "window-7", "oversized", TTL)
            .await
            .is_err()
    );
    for ttl in [Duration::ZERO, sheprd_share::MAX_LIFETIME + TTL] {
        assert!(open(&room.invites, "window-7", "plan", ttl).await.is_err());
    }
}

#[tokio::test]
async fn cancelled_waits_do_not_break_the_next_edit_and_expiry_closes_idle_peers() {
    let room = Room::new();
    let (grant, editor) = open(&room.invites, "window-7", "plan", TTL).await.unwrap();
    let conn = client::connect(room.addr, room.relay.pin).await.unwrap();
    let host = Host::listen(
        grant,
        editor,
        "window-7",
        "plan",
        &Server::start(room.relay.endpoint.clone(), conn)
            .await
            .unwrap(),
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    let mut guest = room.dial(room.offer(&host)).await.unwrap();
    // Poll the receive once and then cancel, as a local UI action would.
    tokio::select! {
        biased;
        result = guest.changed() => panic!("unexpected guest update {result:?}"),
        () = std::future::ready(()) => (),
    }
    assert_eq!(
        guest
            .edit(guest.revision(), set("test", json!(1)))
            .await
            .unwrap(),
        Outcome::Applied
    );
    assert!(timeout(WAIT, guest.changed()).await.unwrap().is_err());
    assert!(host.ended());
}

#[tokio::test]
#[ignore = "registers one short-lived route on Sheprd's public relays with synthetic data"]
async fn public_relay_edits_round_trip() {
    let room = Room::new();
    // The public pool is shared. A listener can succeed while the
    // relay has no more room for dials from this machine.
    let mut connected = None;
    for relay in Relay::public() {
        let endpoint = relay.endpoint.to_string();
        let start = async {
            let server = Server::listen(vec![relay]).await?;
            let host = server
                .invite(&room.invites, "window-7", "plan", TTL)
                .await?;
            let other = server
                .invite(&room.invites, "window-7", "plan", TTL)
                .await?;
            let mut client = Client::new(Relay::public());
            let a = client.join(host.invitation()).await?;
            let b = client.join(other.invitation()).await?;
            Ok::<_, Error>((host, other, a, b))
        }
        .await;
        match start {
            Ok(editors) => {
                eprintln!("Connected both editors through {endpoint}");
                connected = Some(editors);
                break;
            },
            Err(Error::Relay(error)) => eprintln!("{endpoint} unavailable: {error}"),
            Err(error) => panic!("Editing failed: {error}"),
        }
    }
    let (host, _other, mut a, mut b) = connected.expect("no public capacity for two editors");
    assert_eq!(
        a.edit(a.revision(), set("check", json!(true)))
            .await
            .unwrap(),
        Outcome::Applied
    );
    timeout(WAIT, b.changed()).await.unwrap().unwrap();
    assert_eq!(b.value()["check"], true);
    assert_eq!(
        b.edit(b.revision(), set("check", json!(false)))
            .await
            .unwrap(),
        Outcome::Applied
    );
    timeout(WAIT, a.changed()).await.unwrap().unwrap();
    assert_eq!(a.value(), b.value());
    drop(host);
    assert!(timeout(WAIT, a.changed()).await.unwrap().is_err());
}

#[tokio::test]
#[ignore = "exchanges synthetic data with a native guest through a public Sheprd relay"]
async fn public_owner_and_guest_round_trip() {
    let mut room = Room::new();
    for relay in Relay::public() {
        let endpoint = relay.endpoint.to_string();
        let connect = async {
            let server = Server::listen(vec![relay]).await?;
            let host = server
                .invite(&room.invites, "window-7", "plan", TTL)
                .await?;
            let guest = Client::new(Relay::public()).join(host.invitation()).await?;
            Ok::<_, Error>((host, guest))
        }
        .await;
        let (host, mut guest) = match connect {
            Ok(pair) => pair,
            Err(Error::Relay(error)) => {
                eprintln!("{endpoint} unavailable: {error}");
                continue;
            },
            Err(error) => panic!("Editing failed: {error}"),
        };
        room.tell(json!({"doc":"plan","set":["check"],"value":true}));
        timeout(WAIT, guest.changed()).await.unwrap().unwrap();
        assert_eq!(guest.value()["check"], true);
        assert_eq!(
            guest
                .edit(guest.revision(), set("check", json!(false)))
                .await
                .unwrap(),
            Outcome::Applied
        );
        timeout(
            WAIT,
            room.current
                .wait_for(|v| v["window-7"]["plan"]["check"] == false),
        )
        .await
        .unwrap()
        .unwrap();
        drop(host);
        assert!(timeout(WAIT, guest.changed()).await.unwrap().is_err());
        eprintln!("Owner and guest exchanged edits through {endpoint}");
        return;
    }
    panic!("no public relay available for an owner and guest");
}

#[tokio::test]
async fn two_tunnels_on_one_connection_cannot_trade_document_grants() {
    let room = Room::new();
    let first = room.invite().await;
    let server = room.listener.get().unwrap();
    let second = server
        .invite(&room.invites, "window-7", "private", TTL)
        .await
        .unwrap();
    let mut swapped = room.offer(&first);
    swapped.dial = room.offer(&second).dial;
    assert!(room.dial(swapped).await.is_err());

    let connection = client::connect(room.addr, room.relay.pin).await.unwrap();
    let mut client = Client::new(vec![Relay {
        endpoint: room.relay.endpoint.clone(),
        pin: room.relay.pin,
    }]);
    client.connected = Some((room.relay.endpoint.clone(), connection));
    let mut plan = client.join(first.invitation()).await.unwrap();
    let mut private = client.join(second.invitation()).await.unwrap();
    assert_eq!(private.value(), &json!({"secret":"unshared"}));
    assert_eq!(
        plan.edit(plan.revision(), set("secret", json!("plan only")))
            .await
            .unwrap(),
        Outcome::Applied
    );
    assert_eq!(
        private
            .edit(private.revision(), set("kept", json!(true)))
            .await
            .unwrap(),
        Outcome::Applied
    );
    assert_eq!(private.value(), &json!({"secret":"unshared","kept":true}));
    drop(second);
    assert!(timeout(WAIT, private.changed()).await.unwrap().is_err());
    assert_eq!(
        plan.edit(plan.revision(), Edit::Move {
            path: vec![json!("stops")],
            from: 1,
            to: 2
        })
        .await
        .unwrap(),
        Outcome::Applied
    );
    assert_eq!(
        plan.edit(plan.revision(), Edit::Remove {
            path: vec![json!("stops"), json!(1)]
        })
        .await
        .unwrap(),
        Outcome::Applied
    );
    assert_eq!(plan.value()["stops"].as_array().unwrap().len(), 1);
    assert_eq!(plan.value()["stops"][0]["name"], "Porto");
    assert_eq!(plan.value()["secret"], "plan only");
}

#[tokio::test]
async fn an_edit_whose_json_view_exceeds_the_reply_limit_is_refused_without_disconnecting() {
    let mut room = Room::new();
    // Each control character takes 6 bytes in JSON while compressing tightly in Loro.
    room.tell(json!({"doc":"plan","set":["pad"],"value":"\u{0001}".repeat(345_000)}));
    let host = room.invite().await;
    let mut guest = room.dial(room.offer(&host)).await.unwrap();
    assert_eq!(
        guest
            .edit(
                guest.revision(),
                set("overflow", json!("\u{0001}".repeat(5_000)))
            )
            .await
            .unwrap(),
        Outcome::Invalid
    );
    assert!(guest.value().get("overflow").is_none());
    // Inserted empty tables also expand with `_id` fields when projected.
    assert_eq!(
        guest
            .edit(guest.revision(), set("rows", json!(vec![json!({}); 1000])))
            .await
            .unwrap(),
        Outcome::Invalid
    );
    assert!(guest.value().get("rows").is_none());
    assert_eq!(
        guest
            .edit(guest.revision(), set("small", json!("ok")))
            .await
            .unwrap(),
        Outcome::Applied
    );
    // Replacing the large field with a smaller value that still exceeds the
    // remaining ~27 KiB headroom fits once the replaced field is accounted for.
    let replacement = "x".repeat(30_000);
    assert_eq!(
        guest
            .edit(guest.revision(), set("pad", json!(replacement)))
            .await
            .unwrap(),
        Outcome::Applied
    );
    timeout(
        WAIT,
        room.current
            .wait_for(|v| v["window-7"]["plan"]["pad"] == replacement),
    )
    .await
    .unwrap()
    .unwrap();
    let plan = &room.current.borrow()["window-7"]["plan"];
    assert_eq!(plan["small"], "ok");
    assert!(plan.get("overflow").is_none());
    assert!(plan.get("rows").is_none());
}

#[tokio::test]
async fn concurrent_guests_near_the_reply_limit_stay_connected_and_keep_the_view_sendable() {
    let mut room = Room::new();
    // 2,070,000 bytes in JSON (~27 KiB headroom below MAX_VIEW_BYTES).
    room.tell(json!({"doc":"plan","set":["pad"],"value":"\u{0001}".repeat(345_000)}));
    let first = room.invite().await;
    let second = room.invite().await;
    let mut a = room.dial(room.offer(&first)).await.unwrap();
    let mut b = room.dial(room.offer(&second)).await.unwrap();
    // Each edit adds ~18 KiB in JSON: either fits alone, both together exceed RESPONSE.
    let (rev_a, rev_b) = (a.revision(), b.revision());
    let (res_a, res_b) = tokio::join!(
        a.edit(rev_a, set("a", json!("\u{0001}".repeat(3_000)))),
        b.edit(rev_b, set("b", json!("\u{0001}".repeat(3_000)))),
    );
    let (out_a, out_b) = (res_a.unwrap(), res_b.unwrap());
    assert!(
        matches!(
            (out_a, out_b),
            (Outcome::Applied, Outcome::Stale) | (Outcome::Stale, Outcome::Applied)
        ),
        "unexpected concurrent outcomes: {out_a:?}, {out_b:?}"
    );
    // Retrying the stale edit against the fresh view is refused as Invalid without disconnecting.
    let (loser, key) = if out_a == Outcome::Stale {
        (&mut a, "a")
    } else {
        (&mut b, "b")
    };
    assert_eq!(
        loser
            .edit(loser.revision(), set(key, json!("\u{0001}".repeat(3_000))))
            .await
            .unwrap(),
        Outcome::Invalid
    );
    // A brand-new guest can still join and receive the full view.
    let third = room.invite().await;
    let c = room.dial(room.offer(&third)).await.unwrap();
    assert!(c.value().get("a").is_some() ^ c.value().get("b").is_some());
}

#[tokio::test]
async fn out_of_view_container_ids_close_the_stream_without_changing_the_document() {
    let room = Room::new();
    let first = room.invite().await;
    let mut guest = room.dial(room.offer(&first)).await.unwrap();
    assert!(
        guest
            .edit(guest.revision(), Edit::Set {
                path: vec![json!("cid:root-root:Map"), json!("hijack")],
                value: json!(true),
            })
            .await
            .is_err()
    );

    let second = room.invite().await;
    let mut guest = room.dial(room.offer(&second)).await.unwrap();
    assert!(guest.value().get("hijack").is_none());
    let porto = guest.value()["stops"][0]["_id"].clone();
    assert_eq!(
        guest
            .edit(guest.revision(), Edit::Remove {
                path: vec![json!("stops"), json!(1)],
            })
            .await
            .unwrap(),
        Outcome::Applied
    );
    assert!(
        guest
            .edit(guest.revision(), Edit::Set {
                path: vec![porto, json!("done")],
                value: json!(true),
            })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cancelled_edit_and_failed_changed_close_the_guest_tunnel() {
    let room = Room::new();
    let first = room.invite().await;
    let mut guest = room.dial(room.offer(&first)).await.unwrap();
    let rev = guest.revision();
    tokio::select! {
        biased;
        result = guest.edit(rev, set("cancelled", json!(true))) => {
            panic!("edit finished before cancellation: {result:?}");
        }
        () = std::future::ready(()) => (),
    }
    assert!(guest.tunnel.is_none());
    assert!(matches!(guest.changed().await, Err(Error::Closed)));
    assert!(matches!(
        guest.edit(rev, set("after", json!(true))).await,
        Err(Error::Closed)
    ));

    let second = room.invite().await;
    let mut other = room.dial(room.offer(&second)).await.unwrap();
    drop(second);
    assert!(timeout(WAIT, other.changed()).await.unwrap().is_err());
    assert!(other.tunnel.is_none());
}

#[tokio::test]
async fn dropping_a_host_at_max_grants_frees_its_slot_for_the_next_invite() {
    let room = Room::new();
    let conn = client::connect(room.addr, room.relay.pin).await.unwrap();
    let server = Arc::new(
        Server::start(room.relay.endpoint.clone(), conn)
            .await
            .unwrap(),
    );
    let mut invites = tokio::task::JoinSet::new();
    for _ in 0..sheprd_share::MAX_GRANTS {
        let server = Arc::clone(&server);
        let pool = room.invites.clone();
        invites.spawn(async move { server.invite(&pool, "window-7", "plan", TTL).await.unwrap() });
    }
    let mut hosts = Vec::with_capacity(sheprd_share::MAX_GRANTS);
    while let Some(host) = invites.join_next().await {
        hosts.push(host.unwrap());
    }
    hosts.pop();
    let replacement = server
        .invite(&room.invites, "window-7", "plan", TTL)
        .await
        .unwrap();
    let mut guest = room.dial(room.offer(&replacement)).await.unwrap();
    assert_eq!(
        guest
            .edit(guest.revision(), set("slot", json!("reused")))
            .await
            .unwrap(),
        Outcome::Applied
    );
}

#[tokio::test]
async fn cached_client_connection_stays_on_refusal_and_evicts_on_transport_loss() {
    let room = Room::new();
    let revoked = room.invite().await;
    let revoked_link = revoked.invitation().clone();
    drop(revoked);
    let live = room.invite().await;

    let conn = client::connect(room.addr, room.relay.pin).await.unwrap();
    let closer = conn.clone();
    let mut client = Client::new(vec![Relay {
        endpoint: room.relay.endpoint.clone(),
        pin: room.relay.pin,
    }]);
    client.connected = Some((room.relay.endpoint.clone(), conn));

    // A rejected invitation leaves the healthy cached relay connection intact.
    assert!(matches!(
        client.join(&revoked_link).await,
        Err(Error::Relay(client::Error::Refused(_)))
    ));
    assert!(client.connected.is_some());

    // Dropping the transport during a dial evicts the cached connection.
    tokio::spawn(async move {
        closer.close(0u32.into(), b"lost");
    });
    assert!(client.join(live.invitation()).await.is_err());
    assert!(client.connected.is_none());
}

#[tokio::test]
async fn stalled_dial_does_not_head_of_line_block_admission() {
    let room = Room::new();
    let host = room.invite().await;
    let offer = room.offer(&host);
    // Open a valid relay dial stream but stall before sending the Noise handshake.
    let stalled_conn = client::connect(room.addr, room.relay.pin).await.unwrap();
    let _stalled = client::dial(&stalled_conn, offer.route, &offer.dial)
        .await
        .unwrap();
    // A real guest dialing immediately after must complete well under DEADLINE (10s).
    let mut guest = timeout(Duration::from_secs(3), room.dial(room.offer(&host)))
        .await
        .expect("admission stalled behind silent dial")
        .unwrap();
    assert_eq!(
        guest
            .edit(guest.revision(), set("admitted", json!(true)))
            .await
            .unwrap(),
        Outcome::Applied
    );
}

#[tokio::test]
async fn repeated_stale_or_invalid_requests_disconnect_the_guest() {
    let room = Room::new();
    let first = room.invite().await;
    let mut guest = room.dial(room.offer(&first)).await.unwrap();
    let mut disconnected = false;
    for _ in 0..12 {
        match guest.edit(0, set("x", json!(1))).await {
            Ok(Outcome::Stale) => continue,
            Err(_) => {
                disconnected = true;
                break;
            },
            other => panic!("unexpected stale flood result: {other:?}"),
        }
    }
    assert!(disconnected, "stale flood was never disconnected");

    let second = room.invite().await;
    let mut other = room.dial(room.offer(&second)).await.unwrap();
    let mut disconnected = false;
    for _ in 0..12 {
        match other
            .edit(other.revision(), Edit::Remove {
                path: vec![json!("missing"), json!("key")],
            })
            .await
        {
            Ok(Outcome::Invalid) => continue,
            Err(_) => {
                disconnected = true;
                break;
            },
            other => panic!("unexpected invalid flood result: {other:?}"),
        }
    }
    assert!(disconnected, "invalid flood was never disconnected");
}

#[tokio::test]
async fn large_view_reply_amplification_disconnects_within_the_byte_budget() {
    let mut room = Room::new();
    // ~2.04 MiB JSON view, so 3 refused replies exhaust the 6 MiB refused-byte burst.
    room.tell(json!({"doc":"plan","set":["pad"],"value":"\u{0001}".repeat(340_000)}));
    let host = room.invite().await;
    let mut guest = room.dial(room.offer(&host)).await.unwrap();
    let mut replies = 0;
    let mut disconnected = false;
    for _ in 0..8 {
        match guest.edit(0, set("x", json!(1))).await {
            Ok(Outcome::Stale) => replies += 1,
            Err(_) => {
                disconnected = true;
                break;
            },
            other => panic!("unexpected amplification result: {other:?}"),
        }
    }
    assert!(
        disconnected,
        "large-view stale flood was never disconnected"
    );
    assert!(
        replies <= 4,
        "expected refused-byte budget to cut off after <= 4 replies, got {replies}"
    );
}

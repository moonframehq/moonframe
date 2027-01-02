//! Against the relay's own test vectors (its `vectors/websocket.json`).

use {super::*, p256::ecdsa::signature::Verifier as _};

const LISTENER: [u8; 32] = [0x11; 32];

fn identity() -> Identity {
    Identity {
        key: URL_SAFE_NO_PAD.encode(LISTENER),
        secret: URL_SAFE_NO_PAD.encode([7; 32]),
    }
}

#[test]
fn an_address_names_the_listeners_route() {
    let address = identity().address("relay.example.org", "hook").unwrap();
    assert!(address.starts_with(
        "https://relay.example.org/hooks/vGCWGL_oCtjfzI4V32wHwDK8hJW0ZmdL81uFKgFZhTs/"
    ));
    assert!(address.ends_with("/h/hook"));
}

#[test]
fn a_challenge_is_proved_as_the_relay_checks_it() {
    let key = identity().key().unwrap();
    let hello = proof(&key, "relay.example.org/acme", &[0x4e; 32]);
    assert_eq!(hello["key"], "AgIX5hfwtkQ5KCePlpmeaaI6TywVK99tbN9m5bgCgtTt");
    let signature = URL_SAFE_NO_PAD
        .decode(hello["signature"].as_str().unwrap())
        .unwrap();
    let signed = [
        b"sheprd-relay/listen/v1\0relay.example.org/acme\0".as_slice(),
        &[0x4e; 32],
    ]
    .concat();
    let signature = Signature::from_slice(&signature).unwrap();
    key.verifying_key().verify(&signed, &signature).unwrap();
}

#[test]
fn a_delivery_is_read_however_it_is_cut() {
    let head = br#"{"token":"t","headers":[["x-github-event","ping"]],"query":"a=b","received_at":1798329600}"#;
    let mut bytes = Vec::new();
    for part in [head.as_slice(), b"{}"] {
        bytes.extend(u32::try_from(part.len()).unwrap().to_be_bytes());
        bytes.extend(part);
    }
    for cut in 0..bytes.len() {
        assert_eq!(delivery(&bytes[..cut]), Ok(None));
    }
    let whole = delivery(&bytes).unwrap().unwrap();
    assert_eq!(
        (whole.token.as_str(), whole.body.as_slice()),
        ("t", b"{}".as_slice())
    );
    assert_eq!(delivery(&[0xff; 8]), Err(()));
}

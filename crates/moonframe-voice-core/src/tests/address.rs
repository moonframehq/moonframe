use crate::{LocalHttp, local_host, loopback_host, service_base};

#[test]
fn https_goes_anywhere_and_plain_http_only_as_near_as_allowed() {
    for local in [LocalHttp::Never, LocalHttp::Loopback, LocalHttp::Network] {
        assert!(service_base("https://api.example.com/v1", local).is_some());
        assert!(service_base("http://example.com/v1", local).is_none());
        assert!(service_base("ftp://example.com", local).is_none());
        assert!(service_base("not a url", local).is_none());
    }
    assert!(service_base("http://localhost:8000/v1", LocalHttp::Never).is_none());
    assert!(service_base("http://localhost:8000/v1", LocalHttp::Loopback).is_some());
    assert!(service_base("http://127.0.0.1:8000/v1", LocalHttp::Loopback).is_some());
    assert!(service_base("http://[::1]:8080/v1", LocalHttp::Loopback).is_some());
    assert!(service_base("http://192.168.1.4:8000/v1", LocalHttp::Loopback).is_none());
    assert!(service_base("http://192.168.1.4:8000/v1", LocalHttp::Network).is_some());
    assert!(service_base("http://box.local/v1", LocalHttp::Network).is_some());
}

#[test]
fn credentials_in_the_address_are_refused() {
    for address in [
        "http://127.0.0.1:80@evil.com/v1",
        "https://user:pass@api.example.com",
        "https://user@api.example.com",
    ] {
        assert!(
            service_base(address, LocalHttp::Network).is_none(),
            "{address}"
        );
    }
}

#[test]
fn the_base_drops_its_query_and_fragment() {
    let base = service_base(" https://a.example/v1?x=1#y ", LocalHttp::Never).unwrap();
    assert_eq!(base.as_str(), "https://a.example/v1");
}

#[test]
fn local_hosts_are_this_machine_or_its_network() {
    for host in [
        "localhost",
        "LOCALHOST",
        "box.localhost",
        "printer.local",
        "127.0.0.1",
        "127.9.9.9",
        "10.0.0.2",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.0.10",
        "[::1]",
        "[fd00::1]",
        "fc00::2",
        "localhost.",
    ] {
        assert!(local_host(host), "{host}");
    }
    for host in [
        "example.com",
        "localhost.example.com",
        "172.32.0.1",
        "169.254.169.254",
        "[fe80::1]",
        "8.8.8.8",
        "[2001:db8::1]",
    ] {
        assert!(!local_host(host), "{host}");
    }
}

#[test]
fn loopback_is_only_this_machine() {
    for host in ["localhost", "127.0.0.1", "[::1]", "::1"] {
        assert!(loopback_host(host), "{host}");
    }
    for host in [
        "192.168.0.1",
        "box.local",
        "localhost.example.com",
        "10.0.0.1",
    ] {
        assert!(!loopback_host(host), "{host}");
    }
}

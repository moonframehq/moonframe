use {
    crate::{
        Account, Auth, Client, Credential, Error, Next, Pace, Request, Response, Vault, header,
        pace::asks_to_wait,
    },
    secrecy::SecretString,
    std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicU16, AtomicUsize, Ordering},
        },
        time::{Duration, UNIX_EPOCH},
    },
};

const TOKEN: &str = "ghp_a-token";

fn credential(origin: &str) -> Credential {
    Credential {
        origin: origin.to_owned(),
        header: header::AUTHORIZATION,
        prefix: "Bearer ",
        token: SecretString::from(TOKEN),
    }
}

fn as_account(url: &str, account: Account) -> Request {
    let mut request = Request::get(url);
    request.extensions.insert(account);
    request
}

/// Says it saw a request, then its answer.
fn says(
    name: &'static str,
    said: &Arc<Mutex<Vec<String>>>,
) -> impl Fn(Request, Next) -> Result<Response, Error> + use<> {
    let said = said.clone();
    move |request, next| {
        said.lock().unwrap().push(format!("{name} out"));
        let answer = next.run(request);
        said.lock().unwrap().push(format!("{name} back"));
        answer
    }
}

fn with(status: u16, headers: &[(&'static str, &str)]) -> Response {
    let mut response = Response::new(status, "");
    for (name, value) in headers {
        response.headers.insert(*name, value.parse().unwrap());
    }
    response
}

#[test]
fn layers_nest_and_come_and_go() {
    let said = Arc::default();
    let client = Client::new(|_| Ok(Response::new(200, "")));
    client.push("b", says("b", &said));
    client.push("c", says("c", &said));
    client.insert_first("a", says("a", &said));
    client.send(Request::get("https://x.example/")).unwrap();
    let heard: Vec<String> = std::mem::take(&mut *said.lock().unwrap());
    assert_eq!(heard, [
        "a out", "b out", "c out", "c back", "b back", "a back"
    ]);
    client.remove("b");
    // One of a name takes the other's place.
    client.push("a", says("a", &said));
    assert_eq!(client.names(), ["c", "a"]);
    client.send(Request::get("https://x.example/")).unwrap();
    assert_eq!(said.lock().unwrap()[..2], ["c out", "a out"]);
}

#[test]
fn a_request_keeps_the_layers_it_started_with() {
    let client = Arc::new(Client::new(|_| Ok(Response::new(200, ""))));
    let said = Arc::default();
    let changes = Arc::downgrade(&client);
    client.push("first", move |request: Request, next: Next| {
        // From inside a request: neither waits for the other.
        changes.upgrade().unwrap().remove("second");
        next.run(request)
    });
    client.push("second", says("second", &said));
    client.send(Request::get("https://x.example/")).unwrap();
    assert_eq!(said.lock().unwrap().len(), 2);
    client.send(Request::get("https://x.example/")).unwrap();
    assert_eq!(said.lock().unwrap().len(), 2);
}

#[test]
fn a_layer_may_answer_itself() {
    let client = Client::new(|_| panic!("sent"));
    client.push("off", |_: Request, _: Next| {
        Err(Error::Refused("offline".into()))
    });
    let refused = client.send(Request::get("https://x.example/"));
    assert_eq!(refused, Err(Error::Refused("offline".to_owned())));
}

#[test]
fn the_token_is_on_the_request_and_no_layer_sees_it() {
    let vault = Vault::default();
    let signed = vault.keep(credential("https://api.example.com"));
    let sent = Arc::new(Mutex::new(String::new()));
    let seen = sent.clone();
    let client = Client::signed(
        move |request: Request| {
            let value = &request.headers[header::AUTHORIZATION];
            *seen.lock().unwrap() = value.to_str().unwrap().to_owned();
            assert!(!format!("{request:?}").contains(TOKEN), "nor a log below");
            Ok(Response::new(200, "fine"))
        },
        Auth::new(vault.clone()),
    );
    let looks = |request: Request, next: Next| {
        assert!(!format!("{request:?}").contains(TOKEN));
        assert!(request.extensions.get::<Account>().is_some());
        let answer = next.run(request);
        assert!(!format!("{answer:?}").contains(TOKEN));
        answer
    };
    client.push("one", looks);
    // However late a layer comes, it is before the token.
    client.push("last", looks);
    let ask = || as_account("https://api.example.com/user", signed.account());
    client.send(ask()).unwrap();
    assert_eq!(*sent.lock().unwrap(), format!("Bearer {TOKEN}"));
}

#[test]
fn a_token_goes_only_to_its_address_and_only_while_signed_in() {
    let vault = Vault::default();
    let signed = vault.keep(credential("https://api.example.com"));
    let client = Client::signed(|_| panic!("sent"), Auth::new(vault.clone()));
    let account = signed.account();
    for url in [
        "http://api.example.com/user",
        "https://api.example.com.evil.example/",
        "https://api.example.com@evil.example/",
        "https://api.example.com:444/",
        "https://evil.example/https://api.example.com/",
        "https://evil.example",
        "",
    ] {
        let refused = client.send(as_account(url, account));
        assert!(matches!(refused, Err(Error::Refused(_))), "{url}");
    }
    // A layer that sends it elsewhere gets no further.
    client.push("elsewhere", |mut request: Request, next: Next| {
        request.url = "https://evil.example/".to_owned();
        next.run(request)
    });
    assert!(
        client
            .send(as_account("https://api.example.com/", account))
            .is_err()
    );
    client.remove("elsewhere");
    drop(signed);
    assert_eq!(
        client.send(as_account("https://api.example.com/", account)),
        Err(Error::Refused("signed out".to_owned()))
    );
}

#[test]
fn an_answer_that_repeats_the_token_is_not_passed_on() {
    let vault = Vault::default();
    let signed = vault.keep(credential("https://api.example.com"));
    let ask = || as_account("https://api.example.com/", signed.account());
    let body = Client::signed(
        |_| Ok(Response::new(200, format!("you sent {TOKEN}!"))),
        Auth::new(vault.clone()),
    );
    let head = Client::signed(
        |_| Ok(with(200, &[("x-echo", TOKEN)])),
        Auth::new(vault.clone()),
    );
    for client in [body, head] {
        let error = client.send(ask()).unwrap_err();
        assert!(!error.to_string().contains(TOKEN));
    }
}

#[test]
fn a_service_that_says_to_wait_is_left_alone() {
    let (asked, status) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicU16::new(429)));
    let (counts, answers) = (asked.clone(), status.clone());
    let client = Client::new(move |_| {
        counts.fetch_add(1, Ordering::SeqCst);
        Ok(with(answers.load(Ordering::SeqCst), &[(
            "retry-after",
            "1",
        )]))
    });
    client.push("pace", Pace::default());
    let search = || client.send(Request::get("https://x.example/search/issues?q=a"));
    assert_eq!(search(), Err(Error::Limited(Duration::from_secs(1))));
    status.store(200, Ordering::SeqCst);
    assert!(matches!(search(), Err(Error::Limited(_))));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "not sent");
    // Another part of it, and another account, are counted apart.
    client
        .send(Request::get("https://x.example/repos/a/b"))
        .unwrap();
    let signed = Vault::default().keep(credential("https://x.example"));
    let other = as_account("https://x.example/search/issues?q=a", signed.account());
    client.send(other).unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    assert_eq!(search().unwrap().status, 200);
}

#[test]
fn a_refusal_is_told_from_asking_too_often() {
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    let wait = |status, headers: &[(&'static str, &str)]| {
        asks_to_wait(&with(status, headers), now).map(|wait| wait.as_secs())
    };
    let spent = ("x-ratelimit-remaining", "0");
    assert_eq!(wait(403, &[]), None);
    assert_eq!(wait(403, &[("x-ratelimit-remaining", "12")]), None);
    assert_eq!(wait(200, &[spent]), None, "the last one allowed");
    assert_eq!(wait(429, &[]), Some(60));
    assert_eq!(wait(403, &[("retry-after", "30")]), Some(30));
    assert_eq!(wait(403, &[spent, ("x-ratelimit-reset", "1090")]), Some(90));
    assert_eq!(
        wait(403, &[spent, ("x-ratelimit-reset", "10")]),
        Some(1),
        "past"
    );
    assert_eq!(wait(429, &[("retry-after", "999999999")]), Some(3600));
}

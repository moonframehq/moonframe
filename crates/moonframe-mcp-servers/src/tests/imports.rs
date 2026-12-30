//! What other apps here have, and which of it is offered.

use {
    super::*,
    crate::own::{Found, can_connect, sheprds},
    herdr_mcp::{
        client::ClientAuth,
        gateway::{Auth, Record, Settings},
    },
};

fn at(name: &str, url: &str) -> Server {
    Server {
        name: name.to_owned(),
        url: Some(url.to_owned()),
        auth: Auth::Oauth,
        enabled: true,
        ..Server::default()
    }
}

/// It would be added, and then never signed in to.
#[test]
fn a_server_the_user_could_not_sign_in_to_here_is_not_offered() {
    let mut server = at("issues", "https://mcp.example.com/mcp");
    assert!(can_connect(&server));
    server.client_id = Some("app".to_owned());
    assert!(can_connect(&server));
    server.app.client_auth = ClientAuth::Post;
    assert!(!can_connect(&server), "its client secret has no form here");

    // X has a form of its own, which asks for the client ID and says that an
    // app another program uses would sign that one out.
    let mut x = at("x", "https://api.x.com/mcp");
    assert!(!can_connect(&x));
    x.auth = Auth::None;
    assert!(!can_connect(&x));
    x.auth = Auth::Oauth;
    x.client_id = Some("app".to_owned());
    assert!(!can_connect(&x));
    // A key is no app, and signs nobody out.
    x.auth = Auth::Bearer;
    assert!(can_connect(&x));
}

/// In Sheprd's settings, one server that is off and one kept from a folder.
fn from_sheprd() -> Vec<Found> {
    let mut settings = Settings::default();
    for name in ["open", "off", "some"] {
        let mut server = at(name, &format!("https://{name}.example.com/mcp"));
        server.enabled = name != "off";
        let record = Record::new(server);
        let id = record.id;
        settings.put(None, record).unwrap();
        if name == "some" {
            let policy = settings.policies.entry(id).or_default();
            policy.folders.insert("a-folder".to_owned(), false);
        }
    }
    sheprds(&settings).collect()
}

#[test]
fn one_from_sheprd_gets_no_further_than_it_did_there() {
    let mut harness = Harness::new();
    harness.provider.imports = Some(from_sheprd());
    let view = harness.send("shell", json!({}));
    let row = |name: &str| {
        let rows = view["imports"].as_array().unwrap();
        rows.iter().find(|row| row["name"] == name).unwrap().clone()
    };
    assert_eq!(row("open")["limited"], Value::Null);
    assert_eq!(row("off")["off"], true);
    assert_eq!(row("some")["limited"], true);

    for name in ["open", "off", "some"] {
        let import = json!({ "import": name, "source": "Sheprd", "id": 1 });
        harness.send("shell", import);
        assert_eq!(harness.answer()["ok"], true, "{}", harness.answer());
    }
    let view = harness.send("shell", json!({}));
    assert_eq!(server(&view, "off")["state"], "off");
    assert!(gets(&harness, "window-1", "open"));
    assert_eq!(server(&view, "some")["new_chats"], false);
    assert!(!gets(&harness, "window-1", "some"));
    // The user may still give it to one chat.
    let on = json!({ "switch": "some", "chat": "window-1", "on": true });
    harness.send("shell", on);
    assert!(gets(&harness, "window-1", "some"));
    assert!(!gets(&harness, "window-2", "some"));
}

#[test]
fn x_may_be_added_to_only_read() {
    let mut harness = Harness::new();
    let add = json!({ "service": "x", "client_id": "my-app", "read_only": true });
    harness.send("shell", json!({ "add": add, "id": 1 }));
    assert_eq!(harness.answer()["ok"], true, "{}", harness.answer());
    let settings = harness.provider.config.read().unwrap();
    let scope = settings.find("x").unwrap().server.app.scope.clone();
    let scope = scope.unwrap();
    assert!(scope.split(' ').any(|scope| scope == "tweet.read"));
    // Without it the sign-in would last two hours.
    assert!(scope.split(' ').any(|scope| scope == "offline.access"));
    assert!(!scope.contains("write"), "{scope}");
}

/// Simple's servers are not the ones of Moonframe, which runs it.
#[test]
fn each_app_has_a_list_and_a_keyring_of_its_own() {
    let state = std::path::Path::new("/state");
    let moonframe = own::App::of(None, None, state);
    let simple = own::App::of(Some("simple"), Some("Simple"), state);
    assert_eq!(
        (simple.name.as_str(), simple.title.as_str()),
        ("simple", "Simple")
    );
    assert_ne!(moonframe.dir, simple.dir);
    let owner = own::owner(&simple.name, &simple.title, &simple.dir);
    assert_eq!((owner.name, owner.client), ("Simple", "simple"));
    let others = [
        own::owner(&moonframe.name, &moonframe.title, &moonframe.dir),
        own::owner("simple", "Simple", std::path::Path::new("/elsewhere")),
    ];
    for other in others {
        assert_ne!(owner.keyring, other.keyring);
    }
    let again = own::owner(&simple.name, &simple.title, &simple.dir);
    assert!(std::ptr::eq(owner, again));
}

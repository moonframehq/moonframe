use {super::*, moonframe_core::Look};

fn lists() -> Blocking {
    Blocking {
        hosts: vec!["doubleclick.net".to_owned(), "ads.acme.example".to_owned()],
        hide: vec![
            (None, vec![".ad-slot".to_owned()]),
            (Some("news.example".to_owned()), vec![
                "#cookie-dock".to_owned(),
                ".appeal".to_owned(),
            ]),
        ],
    }
}

fn element(block: Option<Blocking>, blocking: bool) -> Browser {
    Browser {
        look: Look::default(),
        id: "reader".to_owned(),
        url: Some("https://news.example/".to_owned()),
        zoom: 1.0,
        navigate: None,
        loading: None,
        folder: None,
        storage: None,
        block: block.map(Arc::new),
        blocking,
    }
}

#[test]
fn the_lists_become_webkits_rules() {
    let rules: serde_json::Value = serde_json::from_str(&rules(&lists())).unwrap();
    let rules = rules.as_array().unwrap();
    assert_eq!(rules.len(), 4);
    assert_eq!(
        rules[0],
        serde_json::json!({
            "trigger": { "url-filter": "^[a-z][a-z0-9.+-]*://([^/?#]+\\.)?doubleclick\\.net[:/?#]" },
            "action": { "type": "block" },
        })
    );
    // Hidden everywhere, then on one site and its subdomains.
    assert_eq!(rules[2]["action"]["selector"], ".ad-slot");
    assert!(rules[2]["trigger"].get("if-domain").is_none());
    assert_eq!(
        rules[3]["trigger"]["if-domain"],
        serde_json::json!(["*news.example"])
    );
    assert_eq!(rules[3]["action"]["selector"], "#cookie-dock, .appeal");
}

#[test]
fn a_hosts_filter_takes_it_and_its_subdomains_alone() {
    // WebKit's filters are regular expressions: check this one's meaning.
    let rules: serde_json::Value = serde_json::from_str(&rules(&lists())).unwrap();
    let filter = rules[0]["trigger"]["url-filter"].as_str().unwrap();
    let matches = |url: &str| {
        // The subset WebKit takes is ordinary regex syntax.
        regex::Regex::new(filter).unwrap().is_match(url)
    };
    assert!(matches("https://doubleclick.net/ad.js"));
    assert!(matches("https://stats.g.doubleclick.net:443/x"));
    assert!(matches("http://doubleclick.net?x=1"));
    assert!(!matches("https://notdoubleclick.net/"));
    assert!(!matches("https://doubleclick.network/"));
    assert!(!matches("https://acme.example/doubleclick.net/"));
}

#[test]
fn the_script_knows_the_hosts_it_answers_for() {
    let script = script(&lists().hosts);
    assert!(script.contains(r#"const hosts = ["doubleclick.net","ads.acme.example"];"#));
    assert!(!script.contains("/*HOSTS*/"));
}

#[test]
fn a_page_waits_for_its_rules_only_while_they_apply() {
    let blocker = Blocker::new(&element(Some(lists()), true));
    let first = blocker.first("https://news.example/".to_owned());
    if cfg!(target_os = "macos") {
        assert_eq!(first, BLANK);
        assert!(blocker.first_script().is_some());
    } else {
        assert_eq!(first, "https://news.example/");
    }
    // Turned off, or none: it goes straight there.
    let off = Blocker::new(&element(Some(lists()), false));
    assert_eq!(
        off.first("https://news.example/".to_owned()),
        "https://news.example/"
    );
    let none = Blocker::new(&element(None, true));
    assert_eq!(
        none.first("https://news.example/".to_owned()),
        "https://news.example/"
    );
    assert!(none.first_script().is_none());
}

#[test]
fn a_change_to_the_lists_or_the_switch_is_noticed_once() {
    let blocker = Blocker::new(&element(Some(lists()), true));
    // The same lists, built again as the view is each frame: no change.
    assert!(!blocker.update(&element(Some(lists()), true)));
    assert!(blocker.update(&element(Some(lists()), false)));
    assert!(!blocker.update(&element(Some(lists()), false)));
    let mut fewer = lists();
    fewer.hosts.pop();
    assert!(blocker.update(&element(Some(fewer), false)));
    assert!(blocker.update(&element(None, false)));
}

#[test]
fn the_lists_key_changes_with_them() {
    let key = lists().key();
    assert_eq!(key, lists().key());
    let mut other = lists();
    other.hide[1].1.pop();
    assert_ne!(key, other.key());
    assert!(identifier(&lists()).starts_with("moonframe-blocking-"));
}

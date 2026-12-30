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
        resume_url: None,
        zoom: 1.0,
        navigate: None,
        loading: None,
        folder: None,
        storage: None,
        profile: None,
        popups: Vec::new(),
        block: block.map(Arc::new),
        blocking,
    }
}

#[test]
fn the_lists_become_webkits_rules() {
    let rules: serde_json::Value = serde_json::from_str(&rules(&lists())).unwrap();
    let rules = rules.as_array().unwrap();
    assert_eq!(rules.len(), 5);
    // Refused where it is a third party to the page only.
    assert_eq!(
        rules[0],
        serde_json::json!({
            "trigger": {
                "url-filter": "^[a-z][a-z0-9.+-]*://([^/?#@]*@)?([^/?#@:]+\\.)?doubleclick\\.net\\.?(:[0-9]+)?[/?#]",
                "load-type": ["third-party"],
            },
            "action": { "type": "block" },
        })
    );
    // Hidden everywhere, then on one site and its subdomains, a rule for
    // each selector, so one WebKit cannot read costs only itself.
    assert_eq!(rules[2]["action"]["selector"], ".ad-slot");
    assert!(rules[2]["trigger"].get("if-domain").is_none());
    for (rule, selector) in rules[3..].iter().zip(["#cookie-dock", ".appeal"]) {
        assert_eq!(
            rule["trigger"]["if-domain"],
            serde_json::json!(["*news.example"])
        );
        assert_eq!(rule["action"]["selector"], selector);
    }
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
    // A user name or password in front changes nothing.
    assert!(matches("https://x@doubleclick.net/ad.js"));
    assert!(matches("https://x:y@stats.doubleclick.net/ad.js"));
    // Nor does the root's trailing dot, which names the same host.
    assert!(matches("https://doubleclick.net./ad.js"));
    assert!(matches("https://stats.doubleclick.net.:443/ad.js"));
    assert!(!matches("https://doubleclick.net.acme.example/"));
    // Nor can one pass for the host.
    assert!(!matches("https://doubleclick.net@acme.example/"));
    assert!(!matches("https://a.doubleclick.net:x@acme.example/"));
    assert!(!matches("https://doubleclick.net:443@acme.example/"));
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
    if cfg!(all(feature = "browser", target_os = "macos")) {
        assert_eq!(first, BLANK);
        // Sent elsewhere meanwhile, it goes there instead, once.
        assert!(blocker.hold("https://news.example/later"));
        assert_eq!(
            blocker.0.borrow().held.as_deref(),
            Some("https://news.example/later")
        );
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
    assert!(!none.hold("https://news.example/later"));
    // While new rules are put in place, an address waits for them too.
    none.0.borrow_mut().settling = true;
    assert!(none.hold("https://news.example/next"));
    assert_eq!(
        none.0.borrow().held.as_deref(),
        Some("https://news.example/next")
    );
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

fn identifier_of(lists: &Blocking) -> String {
    identifier(&rules(lists))
}

#[test]
fn the_lists_identifier_changes_with_them() {
    let id = identifier_of(&lists());
    assert_eq!(id, identifier_of(&lists()));
    assert!(id.starts_with(PREFIX));
    let mut other = lists();
    other.hide[1].1.pop();
    assert_ne!(id, identifier_of(&other));
    // Joined differently, the same characters are other lists.
    let hosts = |hosts: &[&str]| Blocking {
        hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        hide: Vec::new(),
    };
    assert_ne!(
        identifier_of(&hosts(&["ab.example"])),
        identifier_of(&hosts(&["a", "b.example"]))
    );
}

#[test]
fn where_one_sites_selectors_end_is_part_of_the_identifier() {
    let hide = |hide: &[(&str, &[&str])]| Blocking {
        hosts: Vec::new(),
        hide: hide
            .iter()
            .map(|(site, selectors)| {
                (
                    Some((*site).to_owned()),
                    selectors.iter().map(|s| (*s).to_owned()).collect(),
                )
            })
            .collect(),
    };
    assert_ne!(
        identifier_of(&hide(&[("a.example", &[
            "b.example",
            "c.example",
            "d.example"
        ])])),
        identifier_of(&hide(&[
            ("a.example", &["b.example"]),
            ("c.example", &["d.example"])
        ]))
    );
}

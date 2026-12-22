#![allow(clippy::unwrap_used)]

use {
    super::*,
    std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    },
};

fn found(name: &str, seeds: i64, size: i64) -> Found {
    Found {
        name: name.to_owned(),
        link: format!("http://localhost/{name}?apikey=SECRET"),
        source: "Indexer".to_owned(),
        size,
        seeds,
        ..Found::default()
    }
}

fn search_with(results: Vec<Found>) -> Search {
    let mut search = Search {
        saved: Some(Saved::default()),
        ..Search::default()
    };
    search.tabs.push(Tab {
        id: 1,
        query: "q".to_owned(),
        found: results,
        waiting: Vec::new(),
        errors: Vec::new(),
        view: View {
            sort: "seeds".to_owned(),
            descending: true,
            ..View::default()
        },
    });
    search.open = 1;
    search
}

fn names(search: &Search) -> Vec<String> {
    let tab = search.tab().unwrap();
    Search::shown(tab)
        .into_iter()
        .map(|i| tab.found[i].name.clone())
        .collect()
}

#[test]
fn results_sort_and_filter_by_name_seeds_and_size() {
    let mut search = search_with(vec![
        found("Debian netinst", 5, 700_000_000),
        found("Debian DVD", 50, 4_000_000_000),
        found("Arch", 20, 1_000_000_000),
    ]);
    assert_eq!(names(&search), ["Debian DVD", "Arch", "Debian netinst"]);
    search.view(&json!({ "sort": "name" }));
    assert_eq!(names(&search), ["Arch", "Debian DVD", "Debian netinst"]);
    search.view(&json!({ "sort": "name" }));
    assert_eq!(names(&search), ["Debian netinst", "Debian DVD", "Arch"]);
    search.view(&json!({ "name": "debian" }));
    assert_eq!(names(&search), ["Debian netinst", "Debian DVD"]);
    search.view(&json!({ "min_seeds": "10" }));
    assert_eq!(names(&search), ["Debian DVD"]);
    search.view(&json!({ "min_seeds": "", "max_size": 1.5 }));
    assert_eq!(names(&search), ["Debian netinst"]);
    search.view(&json!({ "max_size": "", "min_size": 2 }));
    assert_eq!(names(&search), ["Debian DVD"]);
}

#[test]
fn the_page_shows_no_link_and_keeps_its_list_while_nothing_changes() {
    let search = search_with(vec![found("Debian", 5, 1)]);
    let page = search.page();
    let first = page.get("rows").cloned();
    assert_eq!(page, search.page());
    assert_eq!(first, search.page().get("rows").cloned());
    let Some(Data::VirtualList(rows)) = first else {
        panic!("rows are a list");
    };
    assert_eq!(rows.len(), 1);
    assert!(!format!("{page:?}").contains("SECRET"));
}

#[test]
fn tabs_close_and_the_last_open_one_shows() {
    let mut search = search_with(Vec::new());
    search.tabs.push(Tab {
        id: 2,
        query: "two".to_owned(),
        found: Vec::new(),
        waiting: Vec::new(),
        errors: Vec::new(),
        view: View::default(),
    });
    search.view(&json!({ "tab": 2 }));
    assert_eq!(search.open, 2);
    search.view(&json!({ "close": 2 }));
    assert_eq!(search.open, 1);
    search.view(&json!({ "tab": 9 }));
    assert_eq!(search.open, 1);
}

/// One HTTP answer on a loopback port, and its address.
fn serve_once(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn a_search_asks_each_indexer_and_collects_its_results() {
    let url = serve_once(
        r#"<rss><channel><item><title>Found it</title><link>http://x/1.torrent</link>
        <torznab:attr xmlns:torznab="t" name="seeders" value="3"/></item></channel></rss>"#,
    );
    let mut search = Search {
        saved: Some(Saved::default()),
        ..Search::default()
    };
    search.saved().add("Local", &url, "key".to_owned()).unwrap();
    // The guard on, through a proxy: a loopback indexer is still asked.
    search.start("found", &Some(Vec::new())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !search.tab().unwrap().waiting.is_empty() && Instant::now() < deadline {
        search.collect();
        thread::sleep(Duration::from_millis(20));
    }
    let tab = search.tab().unwrap();
    assert_eq!(tab.errors, Vec::<String>::new());
    assert_eq!(tab.found.len(), 1);
    assert_eq!(tab.found[0].seeds, 3);
    assert!(search.start("  ", &None).is_err());
}

use {super::*, serde_json::json};

fn spot() -> Spot {
    Spot {
        name: "Wilder Ranch State Park".to_owned(),
        lat: 36.9602,
        lon: -122.0857,
    }
}

fn page(index: u64, title: &str, lat: f64) -> Value {
    json!({
        "index": index, "title": title, "extract": "A park.\n", "pageimage": "Hpim1359.jpg",
        "coordinates": [{ "lat": lat, "lon": -122.1 }],
        "fullurl": "https://en.wikipedia.org/wiki/A",
    })
}

fn answer(pages: &[Value]) -> Value {
    let pages: serde_json::Map<String, Value> = pages
        .iter()
        .enumerate()
        .map(|(id, page)| (id.to_string(), page.clone()))
        .collect();
    json!({ "query": { "pages": pages } })
}

fn file(index: u64, name: &str) -> Value {
    json!({
        "index": index, "title": format!("File:{name}"),
        "imageinfo": [{
            "mime": "image/jpeg", "width": 3000, "height": 2000,
            "thumburl": format!("https://upload.wikimedia.org/{index}.jpg?utm_source=x"),
            "descriptionurl": "https://commons.wikimedia.org/wiki/File:A.jpg",
            "extmetadata": {
                "Artist": { "value": "<a href=\"//x\" title=\"y\">Jo &amp; Al</a>" },
                "LicenseShortName": { "value": "CC BY 3.0" },
            },
        }],
    })
}

#[test]
fn the_article_is_the_best_match_that_is_near_and_of_that_name() {
    let far = page(1, "Wilder Ranch", 45.0);
    let other = page(2, "Santa Cruz State Park", 36.97);
    let mut placeless = page(3, "Wilder", 0.0);
    placeless["coordinates"] = Value::Null;
    let right = page(4, "Wilder Ranch State Park", 36.98);
    let found = article(
        &answer(&[right, placeless, other.clone(), far.clone()]),
        &spot(),
    );
    assert_eq!(
        found.map(|article| (article.title, article.about)),
        Some(("Wilder Ranch State Park".to_owned(), "A park.".to_owned()))
    );
    assert_eq!(article(&answer(&[far, other]), &spot()), None);
    assert_eq!(article(&Value::Null, &spot()), None);
}

#[test]
fn photos_say_whose_they_are_and_the_articles_own_comes_first() {
    let found = photos(
        &answer(&[file(2, "Hpim 1359.jpg"), file(1, "Cliffs.jpg")]),
        Some("Hpim_1359.jpg"),
    );
    let urls: Vec<_> = found.iter().map(|photo| photo.url.as_str()).collect();
    assert_eq!(urls, [
        "https://upload.wikimedia.org/2.jpg",
        "https://upload.wikimedia.org/1.jpg"
    ]);
    assert_eq!(found[0].by, "Jo & Al · CC BY 3.0");
    assert_ne!(found[0].file, found[1].file);
}

#[test]
fn what_is_no_photo_of_a_place_or_from_elsewhere_is_left_out() {
    let with = |field: &str, value: Value| {
        let mut page = file(1, "Cliffs.jpg");
        page["imageinfo"][0][field] = value;
        photos(&answer(&[page]), None).len()
    };
    assert_eq!(with("width", json!(3000)), 1);
    for (field, value) in [
        ("width", json!(500)),
        ("height", json!(4000)),
        ("height", json!(500)),
        ("mime", json!("image/svg+xml")),
        ("thumburl", json!("https://wikimedia.org.example.com/a.jpg")),
        ("thumburl", json!("http://upload.wikimedia.org/a.jpg")),
        ("descriptionurl", json!("javascript:alert(1)")),
        // Its licence has to be shown, so it has to be known.
        ("extmetadata", json!({})),
    ] {
        assert_eq!(with(field, value.clone()), 0, "{field} {value}");
    }
    for name in ["Trail map.jpg", "Park sign.jpg", "Logo.jpg"] {
        assert!(photos(&answer(&[file(1, name)]), None).is_empty(), "{name}");
    }
    // Words that only hold one of those.
    assert_eq!(
        photos(&answer(&[file(1, "Signal Hill.jpg")]), None).len(),
        1
    );
}

#[test]
fn names_go_into_an_address_as_data() {
    let mut odd = spot();
    odd.name = "A&B #1 \"é\"|x".to_owned();
    assert!(article_url(&odd).contains("gsrsearch=A%26B%20%231%20%22%C3%A9%22%7Cx&"));
    assert!(named_url("A\"B").contains("%22A%20B%22%20filetype%3Abitmap&"));
}

#[test]
fn long_texts_end_after_a_word() {
    assert_eq!(cut("one two, three", 10), "one two…");
    assert_eq!(cut("one", 3), "one");
    assert_eq!(cut("ééééé", 2), "éé…");
}

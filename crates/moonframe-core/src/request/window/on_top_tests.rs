use super::*;

fn map(pairs: &[(&str, Data)]) -> Data {
    Data::Map(
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    )
}

#[test]
fn a_window_opens_on_top_and_private() {
    let asked = window(&map(&[
        ("open", Data::from("meeting")),
        ("on_top", Data::Bool(true)),
        ("private", Data::Bool(true)),
        ("display", Data::from("external")),
    ]));
    assert_eq!(
        asked,
        Ok(WindowRequest::Open {
            name: "meeting".to_owned(),
            send: None,
            place: Some(WindowPlace {
                display: Some(Display::External),
                on_top: true,
                private: true,
                ..WindowPlace::default()
            }),
            size: None,
            closed: None,
        })
    );
    // Either alone is a place of its own.
    let Ok(WindowRequest::Open {
        place: Some(place), ..
    }) = window(&map(&[
        ("open", Data::from("meeting")),
        ("private", Data::Bool(true)),
    ]))
    else {
        panic!("a private window");
    };
    assert!(place.private && !place.on_top && place.special());
    // False is the same as unset.
    let Ok(WindowRequest::Open { place, .. }) = window(&map(&[
        ("open", Data::from("meeting")),
        ("on_top", Data::Bool(false)),
    ])) else {
        panic!("a window");
    };
    assert!(!place.is_some_and(|place| place.special()));
}

#[test]
fn on_top_and_private_are_true_or_false() {
    for key in ["on_top", "private"] {
        let asked = window(&map(&[
            ("open", Data::from("meeting")),
            (key, Data::from("yes")),
        ]));
        let Err(error) = asked else {
            panic!("{key} = \"yes\" was taken");
        };
        assert!(
            error
                .to_string()
                .contains(&format!("`{key}` is true or false")),
            "{error}"
        );
    }
}

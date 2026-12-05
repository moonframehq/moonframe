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
fn a_mod_opens_as_a_panel_at_the_pointer() {
    let asked = window(&map(&[
        ("open", Data::from("capture")),
        ("panel", Data::Bool(true)),
        ("send", Data::from("start")),
    ]));
    assert_eq!(
        asked,
        Ok(WindowRequest::Open {
            name: "capture".to_owned(),
            send: Some(Data::from("start")),
            place: Some(WindowPlace {
                panel: true,
                ..WindowPlace::default()
            }),
            size: None,
            closed: None,
        })
    );
}

#[test]
fn a_panel_goes_where_the_pointer_is_alone() {
    for (msg, said) in [
        (
            map(&[
                ("open", Data::from("capture")),
                ("panel", Data::Bool(true)),
                ("display", Data::from("external")),
            ]),
            "not with `display` or `fullscreen`",
        ),
        (
            map(&[
                ("open", Data::from("capture")),
                ("panel", Data::Bool(true)),
                ("fullscreen", Data::Bool(true)),
            ]),
            "not with `display` or `fullscreen`",
        ),
        (
            map(&[
                ("open", Data::from("capture")),
                ("panel", Data::from("yes")),
            ]),
            "`panel` is true or false",
        ),
        (
            map(&[
                ("close", Data::from("capture")),
                ("panel", Data::Bool(true)),
            ]),
            "go with `open`",
        ),
    ] {
        let Err(error) = window(&msg) else {
            panic!("{msg:?} was taken");
        };
        assert!(error.to_string().contains(said), "{error}");
    }
}

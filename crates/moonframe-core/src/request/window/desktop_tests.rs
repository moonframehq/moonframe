use super::*;

fn asked(extra: &[(&str, Data)]) -> Result<WindowRequest, Error> {
    window(&Data::Map(
        [("open", Data::from("chats"))]
            .iter()
            .chain(extra)
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    ))
}

fn place(extra: &[(&str, Data)]) -> Option<WindowPlace> {
    match asked(extra) {
        Ok(WindowRequest::Open { place, .. }) => place,
        other => panic!("{other:?}"),
    }
}

fn refused(extra: &[(&str, Data)]) -> String {
    match asked(extra) {
        Err(error) => error.to_string(),
        Ok(request) => panic!("{request:?}"),
    }
}

#[test]
fn a_window_opens_on_the_desktop_at_a_corner() {
    let at = |corner| {
        Some(WindowPlace {
            desktop: true,
            corner: Some(corner),
            ..WindowPlace::default()
        })
    };
    assert_eq!(
        place(&[("desktop", true.into())]),
        at(ScreenCorner::BottomRight)
    );
    for corner in ScreenCorner::ALL {
        assert_eq!(place(&[("desktop", corner.name().into())]), at(corner));
    }
    assert!(place(&[("desktop", true.into())]).is_some_and(|place| place.special()));
    // False is the same as unset.
    assert_eq!(place(&[("desktop", false.into())]), None);
}

#[test]
fn a_window_on_the_desktop_is_under_every_other() {
    for key in ["panel", "on_top", "fullscreen"] {
        let error = refused(&[("desktop", true.into()), (key, true.into())]);
        assert!(error.contains("under every other"), "{error}");
    }
    let error = refused(&[("desktop", "middle".into())]);
    assert!(error.contains("`desktop` is true"), "{error}");
}

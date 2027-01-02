use super::*;

fn staged(desk: &Desk, request: &Request<'_>) -> Staged {
    assemble(&desk.kit(), request, &desk.work(), &Cancel::default()).unwrap()
}

#[test]
fn an_app_holds_the_kit_the_window_and_who_it_is() {
    let desk = Desk::new();
    desk.write("window/style.luau", "return style {}");
    desk.write("window/components/row.luau", "return component {}");
    // None of these goes with it.
    desk.write("window/saved.json", "{}");
    desk.write("window/state.json", "{}");
    desk.write("window/photo.png", "x");
    let window = desk.path("window");
    let mut request = request(&window);
    request.title = "  Sales \"2027\" ";
    request.values = saved(r##"{"#shown":{"n":1}}"##);
    let staged = staged(&desk, &request);
    assert!(staged.app().ends_with("Sales \"2027\".app"));
    let resources = staged.app().join("Contents/Resources");
    fs::write(resources.join("AppIcon.icns"), "icns").unwrap();
    // The player's own reading of it.
    let package = moonframe_player_kit::validate(&resources).unwrap();
    assert_eq!(package.info.title, "Sales \"2027\"");
    assert_eq!(package.info.identity, request.identity);
    assert_eq!(package.info.build, 7);
    assert_eq!(package.info.player, "1.11.0");
    assert_eq!(package.seed.unwrap().parts().len(), 1);
    assert!(package.window.join("components/row.luau").is_file());
    assert_eq!(fs::read(package.icon).unwrap(), ICON);

    assert_eq!(desk.left(), 1);
    drop(staged);
    assert_eq!(desk.left(), 0);
}

#[test]
fn approval_follows_what_is_in_the_app_and_not_which_export_it_is() {
    let desk = Desk::new();
    let window = desk.path("window");
    let first = staged(&desk, &request(&window)).digest();
    let again = Request {
        identity: Identity::random(),
        build: 8,
        ..request(&window)
    };
    assert_eq!(staged(&desk, &again).digest(), first);

    let mut found = vec![first];
    for change in [
        Request {
            title: "Costs",
            ..request(&window)
        },
        Request {
            version: "1.2.1",
            ..request(&window)
        },
        Request {
            icon_png: &ICON[..ICON.len() - 1],
            ..request(&window)
        },
        Request {
            values: saved("{}"),
            ..request(&window)
        },
        Request {
            values: saved(r##"{"#shown":1}"##),
            ..request(&window)
        },
    ] {
        found.push(staged(&desk, &change).digest());
    }
    desk.write("window/components/row.luau", "return component {}");
    found.push(staged(&desk, &request(&window)).digest());
    desk.write("kit/LICENSE", "MIT, again");
    desk.seal();
    found.push(staged(&desk, &request(&window)).digest());
    let all: std::collections::BTreeSet<_> = found.iter().collect();
    assert_eq!(all.len(), found.len(), "each is another app");
}

#[test]
fn what_cannot_be_an_app_leaves_nothing_behind() {
    let desk = Desk::new();
    let window = desk.path("window");
    let kit = desk.kit();
    let refused = |request: &Request<'_>| {
        let made = assemble(&kit, request, &desk.work(), &Cancel::default());
        assert_eq!(desk.left(), 0);
        made.unwrap_err()
    };
    for title in ["", " ", "Sales & Marketing", "a/b", ".hidden", "a:b"] {
        assert!(check_title(title).is_err(), "{title}");
        let error = refused(&Request {
            title,
            ..request(&window)
        });
        assert!(matches!(error, Error::Title(_)), "{title}");
    }
    assert!(check_title(" Sales and Marketing ").is_ok());
    let error = refused(&Request {
        version: "one",
        ..request(&window)
    });
    assert!(error.to_string().contains("not a version"), "{error}");
    let error = refused(&Request {
        icon_png: b"GIF89a",
        ..request(&window)
    });
    assert!(matches!(error, Error::Icon));
    desk.write("window/main.luau", "return mod { view = ");
    assert!(matches!(refused(&request(&window)), Error::Window(_)));
    fs::remove_file(desk.path("window/main.luau")).unwrap();
    assert!(matches!(refused(&request(&window)), Error::Window(_)));
    desk.write("window/main.luau", MAIN);
    let cancel = Cancel::default();
    cancel.cancel();
    let made = assemble(&kit, &request(&window), &desk.work(), &cancel);
    assert!(matches!(made, Err(Error::Cancelled)));
    assert_eq!(desk.left(), 0);
}

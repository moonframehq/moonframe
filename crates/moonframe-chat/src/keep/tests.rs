use {
    super::*,
    crate::{room, room::tests::busy, shown::Shown},
    std::sync::{Arc, Mutex},
};

fn ended(id: usize, favorite: bool) -> Chat {
    Chat {
        favorite,
        ..busy(id, 5, Phase::Ended("gone".to_owned()))
    }
}

/// As many as may be marked, with as many others as `keep` allows, are still
/// all shared: a publish with too many values would be refused whole.
#[test]
fn favorites_stop_where_every_chat_can_still_be_shared() {
    let chats = (0..MOST * 2 + 5).map(|id| ended(id, id < MOST)).collect();
    let mut state = State {
        chats,
        ..State::default()
    };
    trim(&mut state, false, Some(MOST));
    assert_eq!(state.chats.len(), MOST * 2);
    let whole =
        json!({ "chats": room::share(&state.chats, &Shown::default(), true, 0, &json!({})) });
    moonframe_providers::from_json(&whole).unwrap();

    let shared: Shared = Arc::new(Mutex::new(state));
    let mark = |id: usize, on: bool| {
        let id = format!("c{id}");
        favorite(&shared, "shell", &json!({ "favorite": id, "on": on }))
    };
    assert!(mark(MOST, true).unwrap_err().contains("200 favorites"));
    assert!(!lock(&shared).chats[MOST].favorite);
    // One marked already may be again, and one less leaves room for another.
    assert!(mark(0, true).is_ok());
    assert!(mark(0, false).is_ok());
    assert!(mark(MOST, true).is_ok());
}

//! The accounts as Settings lists them.

use super::*;

#[test]
fn settings_lists_an_account_once_signed_in_and_says_who_may_use_it() {
    use {
        crate::service::find,
        moonframe_connections::{Act, Reader, State, Who},
    };
    let mut rig = rig();
    assert!(rig.accounts.connected().unwrap().is_empty());
    rig.sign_in(TOKEN);
    let part = Who::Part("window-1".to_owned());
    let allow = |allowed| Act::Allow {
        who: part.clone(),
        allowed,
    };
    rig.accounts
        .act(&rig.host, "fastmail", allow(true))
        .unwrap();
    let one = rig.accounts.connected().unwrap().remove(0);
    assert_eq!(one.title, find("fastmail").unwrap().name);
    assert_eq!(one.state, State::Connected);
    let reader = |allowed| Reader {
        who: part.clone(),
        allowed,
    };
    assert_eq!(one.readers, [reader(true)]);
    // Turned off, it stays there to be turned on again, and may not ask.
    rig.accounts
        .act(&rig.host, "fastmail", allow(false))
        .unwrap();
    let one = rig.accounts.connected().unwrap().remove(0);
    assert_eq!(one.readers, [reader(false)]);
    rig.say("window-1", read("a"));
    assert_eq!(rig.reply("window-1", "a")["ok"], false);
    let ended = rig.accounts.act(&rig.host, "fastmail", Act::Disconnect);
    ended.unwrap();
    assert!(rig.accounts.connected().unwrap().is_empty());
}

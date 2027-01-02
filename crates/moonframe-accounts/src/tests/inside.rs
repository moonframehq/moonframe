//! What the app's own Rust reads with an account.

use {
    super::*,
    crate::{read as read_inside, signed_in},
    std::sync::mpsc::channel,
};

/// One at a time: the provider that runs is the process's.
#[test]
fn the_app_reads_with_an_account_and_changes_nothing() {
    let _held = STARTS.lock();
    let mut rig = start(Kept::default());
    let ask = |rig: &mut Rig, path: &str| {
        let (told, heard) = channel();
        read_inside("fastmail", path, move |answer| {
            let _ = told.send(answer.map(|read| read.status));
        })
        .unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            rig.accounts.tick(&rig.host);
            match heard.try_recv() {
                Ok(answer) => return answer,
                Err(_) if Instant::now() > until => panic!("no answer"),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    };
    assert!(!signed_in("fastmail"));
    assert!(ask(&mut rig, "/jmap/session").is_err());
    rig.sign_in(TOKEN);
    assert!(signed_in("fastmail") && !signed_in("github"));
    assert_eq!(ask(&mut rig, "/jmap/session"), Ok(200));
    // Held to the service's paths, as a window is.
    assert!(ask(&mut rig, "/jmap/api/").is_err());
    assert!(ask(&mut rig, "/elsewhere").is_err());
    // Nobody is asked, and no window gets a grant out of it.
    assert_eq!(rig.accounts.snapshot()["asks"], json!([]));
    assert_eq!(rig.accounts.snapshot()["grants"], json!([]));
    drop(rig);
    assert!(read_inside("fastmail", "/jmap/session", |_| {}).is_err());
    assert!(!signed_in("fastmail"));
}

//! Exercise a child process without requiring a sound device.
//! Run with `cargo run -p moonframe-desktop --example player_peer`.
//! An audio-enabled application supplies its own Playback adapter.
#[cfg(unix)]
fn main() -> std::io::Result<()> {
    use {
        moonframe_desktop::transport::{self, Outcome, Peer, Playback},
        std::{env, io, process::Command, sync::atomic::AtomicBool},
    };

    // A mono, 8-bit PCM WAV with a single pair of silent samples.
    const SILENCE: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x02\0\0\0\x80\x80";
    struct Fixture;
    impl Playback for Fixture {
        fn finished(&mut self) -> Result<bool, String> {
            Ok(true)
        }
    }

    if env::args_os().nth(1).as_deref() == Some("--player-peer".as_ref()) {
        return transport::serve(|bytes| {
            if bytes != SILENCE {
                return Err("invalid".into());
            }
            Ok(Fixture)
        });
    }
    let peer = Peer::spawn(Command::new(env::current_exe()?).arg("--player-peer"))?;
    let outcome = peer.play("example.1", SILENCE, &AtomicBool::new(false), || {
        println!("running");
    })?;
    println!("{outcome:?}");
    if outcome != Outcome::Completed {
        return Err(io::Error::other("preview did not complete"));
    }
    Ok(())
}

#[cfg(not(unix))]
fn main() {
    eprintln!("The child transport requires Unix. Use the in-process player here.");
}

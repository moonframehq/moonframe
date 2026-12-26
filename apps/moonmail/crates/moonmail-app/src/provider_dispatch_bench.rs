//! What the provider spends finding a message's handler: `just bench-dispatch`.
use {
    super::tests::data,
    crate::provider::*,
    std::time::{Duration, Instant},
};

const SAMPLES: usize = 400;
const PER_SAMPLE: u32 = 500;

/// The handlers of these two do next to nothing, so the time is the
/// dispatcher's: one is near the start of its match, the other is the end.
#[test]
#[ignore = "a timing, run by `just bench-dispatch`"]
fn action_dispatch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut mail = Mail::new(dir.path().to_owned(), false);
    mail.initialize()?;
    for action in ["toggle_scramble", "calendar_leave"] {
        let message = data(json!({"action": action}));
        let mut times = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let messages = vec![message.clone(); PER_SAMPLE as usize];
            let start = Instant::now();
            for message in messages {
                mail.handle(message)?;
            }
            times.push(start.elapsed() / PER_SAMPLE);
        }
        times.sort_unstable();
        let us = |time: Duration| time.as_secs_f64() * 1e6;
        println!(
            "{action:>15}: median {:.3} µs, p95 {:.3} µs a message",
            us(times[SAMPLES / 2]),
            us(times[SAMPLES * 95 / 100])
        );
    }
    Ok(())
}

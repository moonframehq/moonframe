//! What looking an icon up costs as a frame draws it, bundled and the
//! app's own, to compare a change to `icons::icon` before and after.

use {crate::icons::icon, moonframe_core::IconName};

/// Nanoseconds a lookup, the median of nine runs.
fn per_lookup(name: &str) -> f64 {
    let name = IconName::new(name).unwrap();
    const ROUNDS: u32 = 1_000_000;
    let mut runs: Vec<f64> = (0..9)
        .map(|_| {
            let start = std::time::Instant::now();
            for _ in 0..ROUNDS {
                std::hint::black_box(icon(std::hint::black_box(&name)));
            }
            start.elapsed().as_secs_f64() * 1e9 / f64::from(ROUNDS)
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-rune icon_lookup_cost -- --ignored --nocapture"]
fn icon_lookup_cost() {
    println!("bundled: {:.1} ns", per_lookup("cpu"));
    println!(
        "app icon nothing ships: {:.1} ns",
        per_lookup("app-unshipped")
    );
    // One the app's folders ship, read as they load.
    let folder = tempfile::tempdir().unwrap();
    let icons = folder.path().join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(
        icons.join("app-timed.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor"><circle cx="12" cy="12" r="10"/></svg>"#,
    )
    .unwrap();
    crate::icons::set_app_folders(&moonframe_core::Roots::new([folder.path().to_owned()]));
    println!(
        "app icon the folders ship: {:.1} ns",
        per_lookup("app-timed")
    );
}

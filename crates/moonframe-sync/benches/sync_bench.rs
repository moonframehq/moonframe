//! The spike's numbers for `plans/simple-sharing.md`: merging remote edits,
//! loading a large document, and what a day of edits costs on disk.
//!
//! Run with `cargo bench -p moonframe-sync`. Each measure runs on Loro and on
//! yrs, the Rust Yjs, for the choice of library. Times are medians of a few
//! runs, in milliseconds; a frame at 120 Hz has 8.33.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a benchmark whose setup fails should stop at once, loudly"
)]

#[path = "sync_bench/common.rs"]
mod common;
#[path = "sync_bench/loro_side.rs"]
mod loro_side;
#[path = "sync_bench/yrs_side.rs"]
mod yrs_side;

fn main() {
    println!("{:<44} {:>12} {:>12}", "measure", "loro", "yrs");
    let loro = loro_side::measure();
    let yrs = yrs_side::measure();
    for row in &loro {
        let other = yrs
            .iter()
            .find(|y| y.name == row.name)
            .map_or_else(|| "-".to_owned(), |y| y.value.clone());
        println!("{:<44} {:>12} {:>12}", row.name, row.value, other);
    }
}

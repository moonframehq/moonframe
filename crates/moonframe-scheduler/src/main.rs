#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    moonframe_scheduler::run(std::env::args().skip(1).collect())
}

#[cfg(not(unix))]
fn main() {
    eprintln!("moonframe-schedulerd requires Unix sockets");
    std::process::exit(1);
}

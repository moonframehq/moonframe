// keep-sorted start
#[cfg(target_os = "linux")]
mod session;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod studio;
// keep-sorted end

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    session::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The nested River session requires Linux");
    std::process::exit(1);
}

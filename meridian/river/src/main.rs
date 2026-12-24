// keep-sorted start
#[cfg(any(target_os = "linux", test))]
mod looks;
#[cfg(target_os = "linux")]
mod session;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod studio;
// keep-sorted end

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [mode, desktop, folder] = args.as_slice()
        && mode == "--looks"
    {
        return looks::run(desktop.as_ref(), folder.as_ref());
    }
    session::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The nested River session requires Linux");
    std::process::exit(1);
}

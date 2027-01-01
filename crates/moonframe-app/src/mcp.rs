//! The same stdio servers as `moonframe mcp`. A separate link lets the
//! loader skip relocating the window and its providers in every agent tool
//! process, even before Rust gets control.
fn main() -> std::process::ExitCode {
    moonframe::Moonframe::run_mcp()
}

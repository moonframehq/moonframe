use std::{io, process::ExitCode};

fn main() -> io::Result<ExitCode> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let snapshot = env!("CARGO_PKG_NAME") == "moonframe-rune"
        && args.get(1).is_some_and(|v| v == "--snap")
        && args[1..].chunks(2).all(|pair| {
            matches!(pair, [flag, value]
            if matches!(flag.to_str(), Some("--snap" | "--scale" | "--size" | "--at" | "--script"))
            && !value.to_string_lossy().starts_with('-'))
        });
    if args.first().is_none_or(|v| v != "--no-user")
        || (!snapshot && args[1..].iter().any(|v| v != "--check"))
    {
        eprintln!("usage: live_explorer --no-user [--check]");
        return Ok(ExitCode::FAILURE);
    }
    let dir = journey::stage()?;
    let root = dir.path().canonicalize()?;
    let (agent, review) = if std::env::var_os("MOONFRAME_EXPLORER_AGENT").is_some_and(|x| x == "1")
    {
        let goal = std::env::var("MOONFRAME_EXPLORER_GOAL")
            .ok()
            .filter(|g| !g.trim().is_empty() && g.len() <= 512);
        let driver = std::env::var_os("MOONFRAME_EXPLORER_DRIVER")
            .filter(|p| !p.is_empty())
            .map(std::path::PathBuf::from);
        journey::connect_agent(root, goal, driver)
    } else {
        journey::connect(
            root,
            std::env::var_os("MOONFRAME_EXPLORER_STDIO").is_some_and(|x| x == "1"),
        )
    };
    Ok(Moonframe::new("live-explorer")
        .title("Files · Layout review")
        .app_dir(dir.path())
        .native("files", || journey::Files)
        .native("review", move || review.clone())
        .window_agent(agent)
        .run())
}

//! Opens the window exported beside it as an app of its own. Everything it
//! finds wrong is said in the app's name; it never opens Moonframe instead.

// keep-sorted start
mod args;
mod check;
mod content;
// keep-sorted end

use {
    moonframe::{Moonframe, player::Opening},
    std::process::ExitCode,
};

fn main() -> ExitCode {
    let args = match args::parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        },
    };
    if let Some(store) = args.check {
        return check::run(store);
    }
    let app = Moonframe::starter().visible_mods_only(true);
    let entries = app.entry_handle();
    app.run_player(args.background, move |opening: &Opening| {
        content::open(opening, &entries, args.store.as_deref())
    })
}

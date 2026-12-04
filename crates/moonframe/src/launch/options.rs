//! An app's own command-line options: the app declares the ones it takes
//! ([`Moonframe::option`]), and Moonframe leaves those to it, read before
//! anything else (logging, the instance lock, any state) and handed to
//! [`Moonframe::on_options`], while it still refuses any other it does not
//! know. Its own options stay its own: an app cannot declare `--profile`.
//! An app's options come before any word that is no option: the app's
//! folder or a command (`init`, `mockup`...) ends them, and what follows is
//! the command's.

use {super::Moonframe, crate::cli::OWN_OPTIONS, std::sync::OnceLock};

/// What an app's option takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionTakes {
    // keep-sorted start
    /// `--name`, alone.
    Flag,
    /// `--name=value` or `--name value`.
    Value,
    // keep-sorted end
}

/// The app's own options given on the command line, in the order given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppOptions(Vec<(String, Option<String>)>);

impl AppOptions {
    /// The value of `--name`, the last one given.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|(given, value)| given == name && value.is_some())
            .and_then(|(_, value)| value.as_deref())
    }

    /// Every value of `--name`, in the order given.
    pub fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0
            .iter()
            .filter(move |(given, _)| given == name)
            .filter_map(|(_, value)| value.as_deref())
    }

    /// Whether `--name` was given.
    pub fn given(&self, name: &str) -> bool {
        self.0.iter().any(|(given, _)| given == name)
    }
}

/// What runs with the app's options before anything else: an error ends
/// the launch with it.
pub(crate) type OnOptions = Box<dyn FnOnce(&AppOptions) -> Result<(), String>>;

/// The app's options as the command line gave them, once it is read.
static GIVEN: OnceLock<AppOptions> = OnceLock::new();

/// The app's own options given on the command line: empty before the
/// launch reads it, or when none were.
pub fn app_options() -> &'static AppOptions {
    static NONE: AppOptions = AppOptions(Vec::new());
    GIVEN.get().unwrap_or(&NONE)
}

impl Moonframe {
    /// Takes `--name` (and with [`OptionTakes::Value`], its value) on the command
    /// line as the app's own: Moonframe leaves it to the app, which reads it
    /// in [`on_options`](Self::on_options) or [`app_options`]. `name` is
    /// a-z, 0-9 and `-`, and never one of Moonframe's own options.
    pub fn option(mut self, name: &str, takes: OptionTakes) -> Self {
        let plain = !name.is_empty()
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !plain {
            self.errors.push(format!(
                "`--{name}` cannot name an option: use a-z, 0-9 and -"
            ));
        } else if OWN_OPTIONS.iter().any(|(own, _)| *own == name) {
            self.errors.push(format!(
                "`--{name}` is Moonframe's own option; name the app's otherwise"
            ));
        } else if self.options.iter().any(|(declared, _)| declared == name) {
            self.errors.push(format!("`--{name}` is declared twice"));
        } else {
            self.options.push((name.to_owned(), takes));
        }
        self
    }

    /// Runs `hook` with the app's options before anything else happens:
    /// before logging starts, the instance lock is taken or any state is
    /// opened, so an option can choose where those go. An error it returns
    /// ends the launch with that message.
    pub fn on_options(
        mut self,
        hook: impl FnOnce(&AppOptions) -> Result<(), String> + 'static,
    ) -> Self {
        self.on_options = Some(Box::new(hook));
        self
    }
}

/// Takes the app's declared options out of `argv` (the arguments, the
/// program's name left out): what it gave, and the rest for Moonframe. A
/// value-taking option without its value is an error; so is a flag with
/// one. Only those before the first word that is no option are taken (a
/// value of Moonframe's own, `--user DIR`, is none): from a folder or a
/// command on, and after `--`, everything is left alone.
pub(crate) fn split(
    argv: Vec<String>,
    declared: &[(String, OptionTakes)],
) -> Result<(AppOptions, Vec<String>), String> {
    let mut given = Vec::new();
    let mut rest = Vec::new();
    let mut args = argv.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" || !arg.starts_with('-') {
            rest.push(arg);
            rest.extend(args.by_ref());
            break;
        }
        let Some(option) = arg.strip_prefix("--") else {
            rest.push(arg);
            continue;
        };
        if OWN_OPTIONS.contains(&(option, true)) {
            rest.push(arg);
            rest.extend(args.next());
            continue;
        }
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (option, None),
        };
        let Some((_, takes)) = declared.iter().find(|(declared, _)| declared == name) else {
            rest.push(arg);
            continue;
        };
        let value = match (takes, inline) {
            (OptionTakes::Flag, None) => None,
            (OptionTakes::Flag, Some(_)) => return Err(format!("`--{name}` takes no value")),
            (OptionTakes::Value, Some(value)) => Some(value),
            (OptionTakes::Value, None) => Some(
                args.next()
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| format!("`--{name}` needs a value"))?,
            ),
        };
        given.push((name.to_owned(), value));
    }
    Ok((AppOptions(given), rest))
}

/// Takes the app's options out of `argv` and runs its hook with them:
/// the rest, for Moonframe, or why the launch ends.
pub(crate) fn take(launch: &mut Moonframe, argv: Vec<String>) -> Result<Vec<String>, String> {
    // A relaunch keeps their values as given, never read as the folder.
    moonframe_packages::relaunch::keep_values_of(
        launch
            .options
            .iter()
            .filter(|(_, takes)| *takes == OptionTakes::Value)
            .map(|(name, _)| name.clone())
            .collect(),
    );
    let (given, rest) = split(argv, &launch.options)?;
    let given = GIVEN.get_or_init(|| given);
    if let Some(hook) = launch.on_options.take() {
        hook(given)?;
    }
    Ok(rest)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn declared() -> Vec<(String, OptionTakes)> {
        vec![
            ("acme-profile".to_owned(), OptionTakes::Value),
            ("safe-mode".to_owned(), OptionTakes::Flag),
        ]
    }

    #[test]
    fn the_apps_options_are_taken_and_the_rest_left() {
        let (given, rest) = split(
            args(&[
                "--acme-profile=work",
                "--check",
                "--safe-mode",
                "--acme-profile",
                "home",
                "mockup",
            ]),
            &declared(),
        )
        .unwrap();
        assert_eq!(rest, args(&["--check", "mockup"]));
        assert_eq!(given.value("acme-profile"), Some("home"));
        assert_eq!(given.values("acme-profile").collect::<Vec<_>>(), [
            "work", "home"
        ]);
        assert!(given.given("safe-mode"));
        assert!(!given.given("other"));
    }

    #[test]
    fn a_value_goes_with_its_option_and_a_flag_takes_none() {
        for (words, said) in [
            (args(&["--acme-profile"]), "needs a value"),
            (args(&["--acme-profile", "--check"]), "needs a value"),
            (args(&["--safe-mode=yes"]), "takes no value"),
        ] {
            assert!(split(words, &declared()).unwrap_err().contains(said));
        }
        // Undeclared options stay for Moonframe, which refuses them; after
        // `--`, nothing is taken.
        let (given, rest) = split(args(&["--unknown", "--", "--safe-mode"]), &declared()).unwrap();
        assert_eq!(rest, args(&["--unknown", "--", "--safe-mode"]));
        assert!(!given.given("safe-mode"));
    }

    #[test]
    fn a_folder_or_a_command_ends_the_apps_options() {
        let declared = [
            ("acme-profile".to_owned(), OptionTakes::Value),
            ("name".to_owned(), OptionTakes::Value),
        ];
        // `--user DIR`'s folder is Moonframe's value, not the end; `init`
        // is, so its own `--name` stays its own.
        let (given, rest) = split(
            args(&[
                "--user",
                "/tmp/acme",
                "--acme-profile",
                "work",
                "init",
                "notes",
                "--name",
                "notes",
            ]),
            &declared,
        )
        .unwrap();
        assert_eq!(given.value("acme-profile"), Some("work"));
        assert!(!given.given("name"));
        assert_eq!(
            rest,
            args(&["--user", "/tmp/acme", "init", "notes", "--name", "notes"])
        );
        // After the app's folder, an app's option is Moonframe's to refuse.
        let (given, rest) = split(args(&["acme", "--acme-profile", "work"]), &declared).unwrap();
        assert!(!given.given("acme-profile"));
        assert_eq!(rest, args(&["acme", "--acme-profile", "work"]));
    }

    /// Moonframe's own options as `parse_args` reads them in `cli`, the
    /// source of `cli.rs`: each arm's `--names`, and whether it reads a
    /// value (`args.next()`).
    fn read_by_parse_args(cli: &str) -> Vec<(String, bool)> {
        // As checked out: Windows ends its lines with \r\n.
        let cli = cli.replace("\r\n", "\n");
        let body = &cli[cli.find("\nfn parse_args(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        let mut read = Vec::new();
        for arm in body.split("\n            \"").skip(1) {
            let Some((head, does)) = arm.split_once("=>") else {
                continue;
            };
            let takes = does.contains("args.next()");
            for word in format!("\"{head}").split('"') {
                if let Some(name) = word.strip_prefix("--") {
                    read.push((name.to_owned(), takes));
                }
            }
        }
        read.sort();
        read
    }

    #[test]
    fn moonframes_own_options_are_those_parse_args_reads() {
        let mut own: Vec<(String, bool)> = OWN_OPTIONS
            .iter()
            .map(|(name, takes)| ((*name).to_owned(), *takes))
            .collect();
        own.sort();
        assert!(own.iter().any(|(name, takes)| name == "user" && *takes));
        let cli = include_str!("../cli.rs");
        assert_eq!(read_by_parse_args(cli), own);
        assert_eq!(read_by_parse_args(&cli.replace('\n', "\r\n")), own);
    }

    #[test]
    fn moonframes_own_options_and_odd_names_cannot_be_declared() {
        let launch = Moonframe::new("acme")
            .option("profile", OptionTakes::Value)
            .option("Bad Name", OptionTakes::Flag)
            .option("safe-mode", OptionTakes::Flag)
            .option("safe-mode", OptionTakes::Flag);
        assert_eq!(launch.options, [(
            "safe-mode".to_owned(),
            OptionTakes::Flag
        )]);
        assert!(
            launch
                .errors
                .iter()
                .any(|error| error.contains("Moonframe's own"))
        );
        assert!(
            launch
                .errors
                .iter()
                .any(|error| error.contains("cannot name an option"))
        );
        assert!(
            launch
                .errors
                .iter()
                .any(|error| error.contains("declared twice"))
        );
    }
}

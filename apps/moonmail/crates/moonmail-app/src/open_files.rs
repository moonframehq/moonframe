//! Every connected account keeps a socket and its own SQLite files open.
//! macOS starts apps with a limit of 256 open files, which a few dozen accounts use up.
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// macOS refuses a higher soft limit (`OPEN_MAX`), even when the hard one is unlimited.
const WANTED: u64 = 10_240;

/// Raise the soft limit as far as the hard one allows; never lower it.
pub fn raise_limit() {
    let limit = getrlimit(Resource::Nofile);
    let wanted = limit.maximum.map_or(WANTED, |hard| hard.min(WANTED));
    if limit.current.is_none_or(|soft| soft >= wanted) {
        return;
    }
    if let Err(error) = setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(wanted),
            maximum: limit.maximum,
        },
    ) {
        eprintln!("Moonmail: the open file limit was not raised: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raises_the_soft_limit_within_the_hard_one() {
        let before = getrlimit(Resource::Nofile);
        raise_limit();
        let after = getrlimit(Resource::Nofile);
        let wanted = before.maximum.map_or(WANTED, |hard| hard.min(WANTED));
        assert!(after.current.is_none_or(|soft| soft >= wanted));
        assert_eq!(after.maximum, before.maximum);
    }
}

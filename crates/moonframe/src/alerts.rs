//! Sounds and notifications mods ask for (`app:sound`, `app:notify`).
//!
//! - Sounds: a short file from the app's folders (checked by the caller)
//!   or a chime the app makes itself. macOS plays them with `NSSound`;
//!   Linux with `paplay` or `aplay` when one is installed; Windows plays
//!   none yet.
//! - Notifications: macOS posts them with `UNUserNotificationCenter`
//!   when the app runs as a bundle (the system refuses a bare binary);
//!   everywhere else, and from a bare binary, a toast in the window shows
//!   them instead. A click on one brings the window forward, and the mod
//!   that posted it hears it. One posted with `replace` takes the place of
//!   those the mod posted with the same `id`, from this run or an earlier
//!   one. Whether the user lets the app post them is read as it changes,
//!   for `app.notifications`; once they turn them off, the toast shows
//!   them too.
//!
//! Both are rate-limited, so a mod in a loop cannot flood the speakers or
//! the notification centre; so are asking to allow notifications, and web
//! pages opened (`app:open`), so it cannot flood the browser either.

#[cfg(target_os = "macos")]
mod macos;

use {
    moonframe_core::Notification,
    std::{
        collections::VecDeque,
        path::Path,
        time::{Duration, Instant},
    },
};

/// Sounds closer together than this are dropped.
const SOUND_GAP: Duration = Duration::from_millis(150);
/// At most this many notifications in [`NOTIFY_WINDOW`].
const NOTIFY_BURST: usize = 5;
const NOTIFY_WINDOW: Duration = Duration::from_secs(10);
/// At most this many web pages opened in [`NOTIFY_WINDOW`].
const OPEN_BURST: usize = 3;
/// At most this many dialogs to open a variant live in [`NOTIFY_WINDOW`]:
/// a mod can ask for them, so it cannot hold the user in a Cancel loop.
const TRY_BURST: usize = 2;
/// At most this many asks to allow notifications in [`NOTIFY_WINDOW`].
const ASK_BURST: usize = 2;
/// How many of the notifications posted this run with an `id` are kept,
/// for one that replaces them to take back even before the system lists
/// them.
const RECENT: usize = 64;
/// `app:icon` requests closer together than this are refused.
const ICON_GAP: Duration = Duration::from_millis(100);
/// Largest sound file played.
pub(crate) const MAX_SOUND_BYTES: u64 = 2 * 1024 * 1024;

/// Separates the parts of a notification's identifier, which carries
/// who posted it and its `id` through the system and back.
const SEPARATOR: char = '\u{1f}';
/// Where a notification's identifier has its number, one that replaces
/// has this instead.
const REPLACING: &str = "replacing";

/// How a notification was shown.
#[derive(Debug, PartialEq)]
pub(crate) enum Posted {
    /// By the system (macOS, in a bundle).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    System,
    /// Not by the system: the app shows it as a toast.
    Toast,
}

/// Whether the user lets the app post notifications, as `app.notifications`
/// says it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Permission {
    /// The system shows them.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Allowed,
    /// The user turned them off: a toast in the window shows them instead.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Denied,
    /// Not asked yet: the first one posted, or `{ ask = true }`, asks.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Undecided,
    /// No system notifications here (Linux, Windows, a bare binary): a
    /// toast in the window shows them.
    InWindow,
}

impl Permission {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Undecided => "undecided",
            Self::InWindow => "in-window",
        }
    }
}

#[derive(Default)]
pub(crate) struct Alerts {
    last_sound: Option<Instant>,
    last_icon: Option<Instant>,
    posted: VecDeque<Instant>,
    opened: VecDeque<Instant>,
    tried: VecDeque<Instant>,
    asked: VecDeque<Instant>,
    sequence: u64,
    /// The identifiers of the last [`RECENT`] notifications the system
    /// posted this run with an `id`, the oldest first.
    recent: VecDeque<String>,
    #[cfg(target_os = "macos")]
    sounds: macos::Sounds,
}

/// Keeps the times in `times` within [`NOTIFY_WINDOW`] and adds now,
/// unless `burst` of them are there already.
fn admit(times: &mut VecDeque<Instant>, burst: usize) -> bool {
    let now = Instant::now();
    while times
        .front()
        .is_some_and(|at| now.duration_since(*at) >= NOTIFY_WINDOW)
    {
        times.pop_front();
    }
    if times.len() >= burst {
        return false;
    }
    times.push_back(now);
    true
}

impl Alerts {
    /// Whether a web page may open now (`app:open`).
    pub(crate) fn may_open(&mut self) -> bool {
        admit(&mut self.opened, OPEN_BURST)
    }

    /// Whether the user may be asked now to open a variant live
    /// (`app:variants`).
    pub(crate) fn may_ask_to_try(&mut self) -> bool {
        admit(&mut self.tried, TRY_BURST)
    }

    /// Whether the app's icon may change now (`app:icon`).
    pub(crate) fn may_change_icon(&mut self) -> bool {
        let now = Instant::now();
        let may = self
            .last_icon
            .is_none_or(|last| now.duration_since(last) >= ICON_GAP);
        if may {
            self.last_icon = Some(now);
        }
        may
    }

    /// Plays `file`, or the chime when `None`. Too soon after the last one
    /// is an error, as is a file the platform cannot play.
    pub(crate) fn play(&mut self, file: Option<&Path>) -> Result<(), String> {
        let now = Instant::now();
        if self
            .last_sound
            .is_some_and(|last| now.duration_since(last) < SOUND_GAP)
        {
            return Err("sounds closer than 150 ms apart are dropped".to_owned());
        }
        self.last_sound = Some(now);
        self.play_now(file)
    }

    #[cfg(target_os = "macos")]
    fn play_now(&mut self, file: Option<&Path>) -> Result<(), String> {
        match file {
            Some(file) => self.sounds.play_file(file),
            None => self.sounds.play_bytes(&chime()),
        }
    }

    #[cfg(target_os = "linux")]
    fn play_now(&mut self, file: Option<&Path>) -> Result<(), String> {
        let path = match file {
            Some(file) => file.to_owned(),
            None => {
                // The app's own cache, the user's alone: never a fixed name
                // in the shared temporary folder, where another user could
                // leave a file or a link in its place.
                let path = crate::paths::cache().join("chime.wav");
                if !path.is_file() {
                    if let Some(folder) = path.parent() {
                        std::fs::create_dir_all(folder)
                            .map_err(|error| format!("{}: {error}", folder.display()))?;
                    }
                    std::fs::write(&path, chime())
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                }
                path
            },
        };
        // PulseAudio's (PipeWire's too), then ALSA's when the first is
        // missing or fails (no sound server), with no shell between. They
        // run to the end off the main thread, and what failed is logged.
        std::thread::spawn(move || {
            let mut problems = Vec::new();
            for program in ["paplay", "aplay"] {
                let output = std::process::Command::new(program)
                    .arg(&path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .output();
                match output {
                    Ok(output) if output.status.success() => return,
                    Ok(output) => problems.push(format!(
                        "{program}: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    )),
                    Err(error) => problems.push(format!("{program}: {error}")),
                }
            }
            tracing::warn!("no sound played: {}", problems.join("; "));
        });
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn play_now(&mut self, _: Option<&Path>) -> Result<(), String> {
        Err("sounds are not played on this platform yet".to_owned())
    }

    /// Posts `notification` for the mod `from`: by the system where it
    /// can, else it is for a toast. More than [`NOTIFY_BURST`] in
    /// [`NOTIFY_WINDOW`] is an error.
    pub(crate) fn notify(
        &mut self,
        from: &str,
        notification: &Notification,
    ) -> Result<Posted, String> {
        if !admit(&mut self.posted, NOTIFY_BURST) {
            return Err(format!(
                "more than {NOTIFY_BURST} notifications in {} s are dropped",
                NOTIFY_WINDOW.as_secs()
            ));
        }
        self.sequence += 1;
        // One that replaces is always posted as the same, so it takes the
        // place of the last one even before the system lists it.
        let sequence = (!notification.replace).then_some(self.sequence);
        let identifier = identifier(sequence, from, notification.id.as_deref());
        // Those it replaces from this run, also any the system has not
        // listed as delivered yet.
        let replaced = if notification.replace {
            take_replaced(&mut self.recent, &identifier)
        } else {
            Vec::new()
        };
        #[cfg(target_os = "macos")]
        if macos::post(&identifier, notification, &replaced) {
            if notification.id.is_some() && !notification.replace {
                remember(&mut self.recent, identifier);
            }
            return Ok(Posted::System);
        }
        let _ = (identifier, replaced);
        Ok(Posted::Toast)
    }

    /// Asks the user to allow notifications, if they have not answered
    /// yet, telling [`listen`]'s `changed` how it then stands. More than
    /// [`ASK_BURST`] in [`NOTIFY_WINDOW`] is an error.
    pub(crate) fn ask(&mut self) -> Result<(), String> {
        if !admit(&mut self.asked, ASK_BURST) {
            return Err(format!(
                "more than {ASK_BURST} asks to allow notifications in {} s are dropped",
                NOTIFY_WINDOW.as_secs()
            ));
        }
        #[cfg(target_os = "macos")]
        if macos::bundled() {
            macos::ask();
        }
        Ok(())
    }
}

/// Has `clicked` called with the mod and the `id` of each notification the
/// user clicks, from now on: where the system posts them (macOS, in a
/// bundle); and `changed` with whether the user lets the app post them,
/// now and each time that may have changed. Call it once, at launch, so a
/// click that opens the app is heard.
pub(crate) fn listen(
    clicked: impl Fn(String, Option<String>) + Send + Sync + 'static,
    changed: impl Fn(Permission) + Send + Sync + 'static,
) {
    #[cfg(target_os = "macos")]
    if macos::bundled() {
        macos::listen(
            Box::new(move |identifier: &str| {
                if let Some((from, id)) = parse_identifier(identifier) {
                    clicked(from, id);
                }
            }),
            Box::new(changed),
        );
        return;
    }
    let _ = clicked;
    changed(Permission::InWindow);
}

/// Reads again whether the user lets the app post notifications, telling
/// [`listen`]'s `changed`: they may have changed it in the system's
/// settings.
pub(crate) fn refresh() {
    #[cfg(target_os = "macos")]
    if macos::bundled() {
        macos::read_permission();
    }
}

/// A notification's identifier: carrying who posted it and its `id` back
/// when it is clicked; unique with a `sequence`, else the same each time
/// the mod posts that `id`.
fn identifier(sequence: Option<u64>, from: &str, id: Option<&str>) -> String {
    let sequence = sequence.map_or_else(|| REPLACING.to_owned(), |sequence| sequence.to_string());
    format!(
        "moonframe{SEPARATOR}{sequence}{SEPARATOR}{from}{SEPARATOR}{}",
        id.unwrap_or("")
    )
}

/// Who posted the notification `identifier`, and its `id`.
fn parse_identifier(identifier: &str) -> Option<(String, Option<String>)> {
    let mut parts = identifier.split(SEPARATOR);
    if parts.next()? != "moonframe" {
        return None;
    }
    let _sequence = parts.next()?;
    let from = parts.next().filter(|from| !from.is_empty())?;
    let id = parts.next()?;
    Some((from.to_owned(), (!id.is_empty()).then(|| id.to_owned())))
}

/// Whether the notification `other` is one that `identifier`, posted with
/// `replace`, takes the place of: the same mod's, with the same `id`.
fn replaced_by(identifier: &str, other: &str) -> bool {
    other != identifier
        && parse_identifier(identifier)
            .is_some_and(|posted| parse_identifier(other).is_some_and(|other| other == posted))
}

/// Keeps `identifier`, of a notification posted with an `id`, among the
/// last [`RECENT`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn remember(recent: &mut VecDeque<String>, identifier: String) {
    if recent.len() >= RECENT {
        recent.pop_front();
    }
    recent.push_back(identifier);
}

/// Takes out of `recent` those that `identifier`, posted with `replace`,
/// takes the place of.
fn take_replaced(recent: &mut VecDeque<String>, identifier: &str) -> Vec<String> {
    let (replaced, kept): (Vec<String>, Vec<String>) = std::mem::take(recent)
        .into_iter()
        .partition(|other| replaced_by(identifier, other));
    *recent = kept.into();
    replaced
}

/// A short two-note chime as a WAV file: 16-bit mono at 44.1 kHz, made
/// here rather than shipped.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub(crate) fn chime() -> Vec<u8> {
    const RATE: u32 = 44_100;
    let notes = [(880.0_f32, 0.0_f32), (1318.5, 0.11)];
    let length = (RATE as f32 * 0.45) as usize;
    let samples: Vec<i16> = (0..length)
        .map(|index| {
            let time = index as f32 / RATE as f32;
            let value: f32 = notes
                .iter()
                .filter(|(_, start)| time >= *start)
                .map(|(frequency, start)| {
                    let since = time - start;
                    // A soft attack, then a bell's fall.
                    let envelope = (since / 0.005).min(1.0) * (-since * 9.0).exp();
                    (std::f32::consts::TAU * frequency * since).sin() * envelope * 0.3
                })
                .sum();
            (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        })
        .collect();
    let data = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_chime_is_a_short_wav() {
        let wav = chime();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize,
            wav.len() - 8
        );
        assert!(wav.len() < MAX_SOUND_BYTES as usize);
        // Not silent.
        assert!(wav[44..].iter().any(|byte| *byte != 0));
    }

    #[test]
    fn a_notification_says_who_posted_it_when_clicked() {
        let identifier = identifier(Some(7), "agents/list#main", Some("pane-3"));
        assert_eq!(
            parse_identifier(&identifier),
            Some(("agents/list#main".to_owned(), Some("pane-3".to_owned())))
        );
        assert_eq!(
            parse_identifier(&super::identifier(Some(8), "agents", None)),
            Some(("agents".to_owned(), None))
        );
        assert_eq!(parse_identifier("someone else's"), None);
    }

    #[test]
    fn one_that_replaces_takes_the_place_of_the_mods_with_its_id() {
        let replacing = identifier(None, "share", Some("upload"));
        assert_eq!(replacing, identifier(None, "share", Some("upload")));
        assert_eq!(
            parse_identifier(&replacing),
            Some(("share".to_owned(), Some("upload".to_owned())))
        );
        for (other, replaced) in [
            (identifier(Some(3), "share", Some("upload")), true),
            (identifier(Some(4), "share", Some("download")), false),
            (identifier(Some(5), "share", None), false),
            (identifier(Some(6), "other", Some("upload")), false),
            ("someone else's".to_owned(), false),
            // Itself the system replaces as it posts it again.
            (replacing.clone(), false),
        ] {
            assert_eq!(replaced_by(&replacing, &other), replaced, "{other:?}");
        }
    }

    #[test]
    fn one_that_replaces_takes_back_those_posted_this_run() {
        let mut recent = VecDeque::new();
        for (sequence, id) in [(1, "upload"), (2, "download"), (3, "upload")] {
            remember(&mut recent, identifier(Some(sequence), "share", Some(id)));
        }
        let replacing = identifier(None, "share", Some("upload"));
        assert_eq!(take_replaced(&mut recent, &replacing), [
            identifier(Some(1), "share", Some("upload")),
            identifier(Some(3), "share", Some("upload")),
        ]);
        assert_eq!(recent, [identifier(Some(2), "share", Some("download"))]);
        assert!(take_replaced(&mut recent, &replacing).is_empty());

        // Only the last few are kept.
        for sequence in 0..RECENT as u64 * 2 {
            remember(&mut recent, identifier(Some(sequence), "share", Some("x")));
        }
        assert_eq!(recent.len(), RECENT);
        assert_eq!(
            recent.front(),
            Some(&identifier(Some(RECENT as u64), "share", Some("x")))
        );
    }

    #[test]
    fn asking_to_allow_notifications_is_rate_limited() {
        let mut alerts = Alerts::default();
        for _ in 0..ASK_BURST {
            assert!(alerts.ask().is_ok());
        }
        assert!(alerts.ask().unwrap_err().contains("asks to allow"));
    }

    #[test]
    fn sounds_and_notifications_are_rate_limited() {
        let mut alerts = Alerts {
            last_sound: Some(Instant::now()),
            ..Alerts::default()
        };
        assert!(alerts.play(None).unwrap_err().contains("150 ms"));

        let mut alerts = Alerts::default();
        let notification = Notification {
            title: "Done".to_owned(),
            body: String::new(),
            id: None,
            replace: false,
        };
        // Pretend the window already posted its burst.
        alerts.posted = std::iter::repeat_n(Instant::now(), NOTIFY_BURST).collect();
        assert!(
            alerts
                .notify("agents", &notification)
                .unwrap_err()
                .contains("more than 5")
        );
        alerts.posted = std::iter::repeat_n(
            Instant::now().checked_sub(NOTIFY_WINDOW).unwrap(),
            NOTIFY_BURST,
        )
        .collect();
        assert!(alerts.notify("agents", &notification).is_ok());
        assert_eq!(alerts.posted.len(), 1, "the old ones were forgotten");
    }
}

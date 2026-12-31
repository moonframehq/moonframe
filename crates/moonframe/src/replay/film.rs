//! `moonframe replay film`, `check` and `stats`.

use {
    super::{
        Asked, LOG, PROGRESS,
        player::{Day, Player},
        pointer, record,
        texts::{Texts, history},
    },
    crate::movie::Movie,
    image::{RgbaImage, imageops},
    moonframe_packages::paths::Folders,
    moonframe_replay::{Event, Reader},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        io::{self, Write as _},
        path::{Path, PathBuf},
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// How long a click's ring shows, in the film's time.
const RING: Duration = Duration::from_millis(450);
/// Pictures waiting for the encoder, each several megabytes.
const WAITING: usize = 4;
/// The most H.264 encoders take, in pixels.
const LARGEST: (f32, f32) = (4096., 2304.);
/// Two pixels are the same up to this difference in a channel.
const CLOSE: u8 = 12;

fn open(folders: &Folders, asked: &Asked) -> Result<Player, String> {
    let mut day = Day::read(&asked.folder)?;
    let texts = match history(&asked.chat, folders.profile.as_deref()) {
        Some(path) => {
            let chats: BTreeSet<&str> = day.said.chats().collect();
            Texts::read(&path, &chats)?
        },
        None => Texts::default(),
    };
    day.said.resolve(&texts);
    Player::open(folders, day)
}

/// The times of the log each picture of the film shows: `speed` times as fast,
/// without what is not worth showing, and with pauses cut to `quiet`.
fn times(day: &Day, asked: &Asked) -> Vec<u64> {
    let step = 1000. * asked.speed / asked.rate as f64;
    let (mut times, mut at) = (Vec::new(), 0_f64);
    let mut busy = day.busy.iter().copied().peekable();
    let mut last = 0;
    loop {
        at = at.max(day.worth(at as u64) as f64);
        // The end itself is skipped to when how it was stopped is.
        if at > day.end as f64 || (at == day.end as f64 && day.is_skipped_to(day.end)) {
            break;
        }
        times.push(at as u64);
        while let Some(when) = busy.next_if(|when| *when as f64 <= at) {
            last = when;
        }
        at += step;
        let next = busy.peek().copied().unwrap_or(day.end + 1);
        if at - last as f64 > asked.quiet as f64 && next as f64 > at {
            // On to just before something happens.
            at = next as f64;
        }
    }
    times
}

/// Takes the name `out` for a film, with an empty file: whoever made it may
/// delete it, and nobody else has that name.
pub(super) fn take_name(out: &Path) -> io::Result<()> {
    fs::File::create_new(out).map(drop)
}

/// A new folder beside the film `out` for it to be in while it is made, which
/// goes with what is in it: nothing can play a part of a film.
fn unfinished(out: &Path) -> io::Result<tempfile::TempDir> {
    let beside = out
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    tempfile::Builder::new().prefix(".film-").tempdir_in(beside)
}

pub(super) fn film(folders: &Folders, asked: &Asked) -> Result<String, String> {
    let out = asked.out.as_ref().ok_or("say where: --out FILE.mp4")?;
    // The app that asks took the name.
    if !asked.taken {
        take_name(out).map_err(|error| format!("{}: {error}", out.display()))?;
    }
    let held = record::hold(&asked.folder);
    let made = draw_beside(folders, asked, out);
    drop(held);
    if made.is_err() {
        // Its name was taken for this film.
        let _ = fs::remove_file(out);
    }
    if asked.once {
        record::forget(&asked.folder)?;
    }
    made
}

fn draw_beside(folders: &Folders, asked: &Asked, out: &Path) -> Result<String, String> {
    let failed = |error: io::Error| format!("{}: {error}", out.display());
    let part = unfinished(out).map_err(failed)?;
    let film = part.path().join("film.mp4");
    let made = draw(folders, asked, &film)?;
    fs::rename(&film, out).map_err(failed)?;
    Ok(format!("{}: {made}", out.display()))
}

/// Encodes the pictures sent, on a thread of its own; what came of it. One that
/// failed is told of before the encoder is let go, which may never return.
fn encoder(
    path: PathBuf,
    size: (u32, u32),
    rate: usize,
) -> (
    mpsc::SyncSender<RgbaImage>,
    mpsc::Receiver<Result<(), String>>,
) {
    let (send, pictures) = mpsc::sync_channel::<RgbaImage>(WAITING);
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut movie = match Movie::new(&path, (size.0 as usize, size.1 as usize), rate) {
            Ok(movie) => movie,
            Err(problem) => return tell.send(Err(problem)),
        };
        let added = pictures.iter().try_for_each(|mut picture| {
            if (picture.width(), picture.height()) != size {
                picture = fitted(&picture, size);
            }
            for pixel in picture.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            movie.add(&picture)
        });
        match added {
            Ok(()) => tell.send(movie.finish()),
            Err(problem) => tell.send(Err(problem)),
        }
    });
    (send, told)
}

/// Says how much of a film is made, each time that is another percent.
struct Progress {
    asked: bool,
    all: usize,
    said: Option<usize>,
}

impl Progress {
    fn say(&mut self, done: usize) {
        let percent = done * 100 / self.all.max(1);
        if self.asked && self.said != Some(percent) {
            self.said = Some(percent);
            // Who asked may have quit: the film is made all the same.
            let _ = writeln!(io::stdout(), "{PROGRESS}{percent}");
        }
    }
}

fn draw(folders: &Folders, asked: &Asked, out: &Path) -> Result<String, String> {
    let since = Instant::now();
    let mut player = open(folders, asked)?;
    let times = times(player.day(), asked);
    player.go_to(times.first().copied().unwrap_or_default())?;
    player.settle()?;
    let opened = since.elapsed();
    let mut last = player.picture()?;
    let size = film_size(player.day().largest(), player.scale);
    let (send, encoded) = encoder(out.to_owned(), size, asked.rate);
    let (mut alike, mut missing) = (0, 0);
    let mut ring: Option<(u64, usize)> = None;
    let ring_length = (RING.as_secs_f64() * asked.rate as f64).max(1.);
    let mut progress = Progress {
        asked: asked.progress,
        all: times.len(),
        said: None,
    };
    let step = Duration::from_secs(1) / asked.rate as u32;
    for (index, at) in times.iter().enumerate() {
        progress.say(index);
        let passed = index > 0 && player.pass(step)?;
        if player.go_to(*at)? || passed {
            last = player.picture()?;
        } else {
            alike += 1;
        }
        missing = missing.max(player.back.missing);
        if let Some(clicked) = player.clicked
            && player.day().worth(clicked) == clicked
            && ring.is_none_or(|(when, _)| when != clicked)
        {
            ring = Some((clicked, index));
        }
        let mut picture = last.clone();
        if let Some(pointer) = player.pointer {
            let grown = ring.map(|(_, from)| (index - from) as f64 / ring_length);
            let grown = grown.filter(|grown| *grown < 1.).map(|grown| grown as f32);
            pointer::draw(&mut picture, pointer, player.scale, grown);
        }
        if send.send(picture).is_err() {
            break;
        }
    }
    drop(send);
    encoded.recv().map_err(|_| "the encoder failed")??;
    let (took, size) = (
        since.elapsed(),
        fs::metadata(out).map_or(0, |file| file.len()),
    );
    let count = times.len();
    Ok(format!(
        "{:.1} s of film for {:.1} s of log, {:.1} MB\n\
         made in {:.1} s (opening {:.1}): views {:.1}, {} frames {:.1}, pictures {:.1}\n\
         {count} pictures, {alike} same as the one before; {missing} messages without their text",
        count as f64 / asked.rate as f64,
        player.day().end as f64 / 1000.,
        size as f64 / 1e6,
        took.as_secs_f64(),
        opened.as_secs_f64(),
        player.took.views.as_secs_f64(),
        player.took.drawn,
        player.took.frames.as_secs_f64(),
        player.took.pictures.as_secs_f64(),
    ))
}

/// The film's size, for a window that was `largest` points at most: even, and
/// no larger than an encoder takes.
fn film_size((width, height): (f32, f32), scale: f32) -> (u32, u32) {
    let (width, height) = (width * scale, height * scale);
    let part = (LARGEST.0 / width).min(LARGEST.1 / height).min(1.);
    let even = |side: f32| ((side * part).round() as u32 / 2 * 2).max(2);
    (even(width), even(height))
}

/// `picture` in the middle of one of another size, never larger than it is.
fn fitted(picture: &RgbaImage, (width, height): (u32, u32)) -> RgbaImage {
    let part = (width as f32 / picture.width() as f32)
        .min(height as f32 / picture.height() as f32)
        .min(1.);
    let scaled = |side: u32| ((side as f32 * part) as u32).max(1);
    let small = imageops::resize(
        picture,
        scaled(picture.width()),
        scaled(picture.height()),
        imageops::FilterType::Triangle,
    );
    let mut whole = RgbaImage::from_pixel(width, height, image::Rgba([24, 24, 26, 255]));
    let middle = |all: u32, side: u32| i64::from((all - side.min(all)) / 2);
    let at = (middle(width, small.width()), middle(height, small.height()));
    imageops::overlay(&mut whole, &small, at.0, at.1);
    whole
}

/// Draws the window at each time a picture was kept, and compares them.
pub(super) fn check(folders: &Folders, asked: &Asked) -> Result<String, String> {
    let out = asked.out.as_ref().ok_or("say where: --out FOLDER")?;
    fs::create_dir_all(out).map_err(|error| error.to_string())?;
    let mut player = open(folders, asked)?;
    let pictures: Vec<(u64, String)> = (player.day().events.iter())
        .filter_map(|(at, event)| match event {
            Event::Picture(name) => Some((*at, name.clone())),
            _ => None,
        })
        .collect();
    let mut said = String::new();
    let (mut total, mut same) = (0., 0);
    for (at, name) in &pictures {
        let was =
            image::open(picture_path(&asked.folder, name)?).map_err(|error| error.to_string())?;
        let was = was.into_rgba8();
        player.go_to(*at)?;
        let width = player.width()?;
        player.set_scale(was.width() as f32 / width);
        player.settle()?;
        let shown = player.picture()?;
        let (apart, marked) = compare(&was, &shown);
        let saved = shown.save(out.join(format!("{at}-replay.png")));
        saved.map_err(|error| error.to_string())?;
        if apart > 0. {
            let saved = marked.save(out.join(format!("{at}-apart.png")));
            saved.map_err(|error| error.to_string())?;
        }
        total += apart;
        same += usize::from(apart == 0.);
        let text = format!(
            "{at:>8} ms  {:>7.3}% apart  {} texts missing\n",
            apart * 100.,
            player.back.missing
        );
        said.push_str(&text);
    }
    let count = pictures.len().max(1);
    Ok(format!(
        "{said}{} pictures: {same} the same, {:.3}% of pixels apart on average",
        pictures.len(),
        total * 100. / count as f64
    ))
}

/// Where the log's picture `name` is. Only one a recorder kept, `<time>.png` in
/// the recording itself: a log someone made up could name any picture.
fn picture_path(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let time = name.strip_suffix(".png").unwrap_or_default();
    let kept = !time.is_empty() && time.bytes().all(|letter| letter.is_ascii_digit());
    let path = folder.join(name);
    if !kept || path.is_symlink() {
        return Err(format!("not a picture of this recording: {name}"));
    }
    Ok(path)
}

/// The part of the pixels that differ, and where, in red over what it was.
fn compare(was: &RgbaImage, shown: &RgbaImage) -> (f64, RgbaImage) {
    let mut marked = was.clone();
    if was.dimensions() != shown.dimensions() {
        return (1., marked);
    }
    let mut apart = 0_u64;
    for (pixel, other) in marked.pixels_mut().zip(shown.pixels()) {
        let far = (0..3).any(|channel| pixel.0[channel].abs_diff(other.0[channel]) > CLOSE);
        if far {
            apart += 1;
            pixel.0 = [255, 0, 60, 255];
        } else {
            pixel.0 = pixel.0.map(|channel| channel / 2 + 100);
        }
    }
    let all = u64::from(was.width()) * u64::from(was.height());
    (apart as f64 / all.max(1) as f64, marked)
}

/// What a log holds, by kind and key.
pub(super) fn stats(asked: &Asked) -> Result<String, String> {
    let path = asked.folder.join(LOG);
    let failed = |error: io::Error| format!("{}: {error}", path.display());
    let mut reader = Reader::open(&path).map_err(failed)?;
    let mut kinds: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let (mut end, mut plain) = (0, 0);
    while let Some((at, event, bytes)) = reader.next_event().map_err(failed)? {
        let kind = match event {
            Event::Host(key, _) => format!("app.{key}"),
            Event::HostGone(key) => format!("app.{key} gone"),
            Event::State(key, _) => format!("state of {key}"),
            Event::Source(..) => "files".to_owned(),
            Event::Field(..) => "fields".to_owned(),
            Event::Start { .. } | Event::End | Event::Look(_) | Event::Skip(_) => {
                "window".to_owned()
            },
            Event::Picture(_) => "pictures' names".to_owned(),
            Event::Move(..) => "pointer moves".to_owned(),
            Event::Down(..) | Event::Up(..) => "clicks".to_owned(),
            Event::Wheel(..) => "wheel".to_owned(),
        };
        let (count, size) = kinds.entry(kind).or_default();
        *count += 1;
        *size += bytes;
        (end, plain) = (at, plain + bytes);
    }
    let packed = fs::metadata(&path).map_err(failed)?.len();
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(_, (_, size))| std::cmp::Reverse(*size));
    let mut said = String::new();
    for (kind, (count, size)) in kinds {
        said.push_str(&format!("{size:>10} bytes  {count:>6} times  {kind}\n"));
    }
    let hours = end as f64 / 3.6e6;
    Ok(format!(
        "{said}{:.1} s, {plain} bytes, {packed} packed: {:.2} MB an hour",
        end as f64 / 1000.,
        packed as f64 / 1e6 / hours.max(1e-9)
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_log_names_only_pictures_of_its_own_recording() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let linked = folder.join("7.png");
        std::os::unix::fs::symlink("/etc/hosts", linked).unwrap();
        assert_eq!(
            picture_path(folder, "12.png").unwrap(),
            folder.join("12.png")
        );
        for name in [
            "",
            ".png",
            "7.png",
            "../12.png",
            "/tmp/12.png",
            "a.png",
            "12.jpg",
        ] {
            assert!(picture_path(folder, name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_film_s_name_is_taken_once() {
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("2026-12-30 10.00.00.mp4");
        fs::write(&out, "another's").unwrap();
        assert!(take_name(&out).is_err());
        assert_eq!(fs::read(&out).unwrap(), b"another's");
    }

    #[test]
    fn a_film_that_fails_deletes_only_what_it_made() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("day.part.mp4"), "another's").unwrap();
        let [none, out] = ["none", "day.mp4"].map(|name| path(name).display().to_string());
        let words = [none, "--out".to_owned(), out];
        let asked = Asked::read(&words).unwrap();
        let nowhere = Folders {
            builtin: path("app"),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        film(&nowhere, &asked).unwrap_err();
        let left = fs::read_dir(folder.path()).unwrap().flatten();
        let left: Vec<_> = left.map(|file| file.file_name()).collect();
        assert_eq!(left, ["day.part.mp4"]);
    }

    #[test]
    fn a_film_holds_the_window_at_its_largest() {
        assert_eq!(film_size((1180., 788.), 2.), (2360, 1576));
        assert_eq!(film_size((680.5, 185.), 1.), (680, 184));
        let (width, height) = film_size((3008., 1692.), 2.);
        assert!(width <= 4096 && height <= 2304 && width > 4000);
        let small = RgbaImage::from_pixel(10, 10, image::Rgba([255; 4]));
        let whole = fitted(&small, (30, 20));
        let white = whole.pixels().filter(|pixel| pixel.0 == [255; 4]).count();
        assert_eq!((whole.dimensions(), white), ((30, 20), 100));
    }
}

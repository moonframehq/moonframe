//! `moonframe replay film`, `check` and `stats`.

use {
    super::{
        Asked, LOG,
        player::{Day, Player},
        pointer,
        texts::{Texts, history},
    },
    crate::movie::Movie,
    image::{RgbaImage, imageops},
    moonframe_packages::paths::Folders,
    moonframe_replay::{Event, Reader},
    std::{
        collections::BTreeMap,
        fs,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// How long a click's ring shows, in the film's time.
const RING: Duration = Duration::from_millis(450);
/// Pictures waiting for the encoder, each several megabytes.
const WAITING: usize = 4;
/// Two pixels are the same up to this difference in a channel.
const CLOSE: u8 = 12;

fn open(folders: &Folders, asked: &Asked) -> Result<Player, String> {
    let day = Day::read(&asked.folder)?;
    let mut chats: Vec<&str> = day.said.marks().map(|(chat, _)| chat).collect();
    chats.sort_unstable();
    chats.dedup();
    let texts = match history(folders.profile.as_deref()) {
        Some(path) => Texts::read(&path, &chats)?,
        None => Texts::default(),
    };
    Player::open(folders, day, texts)
}

/// The times of the log each picture of the film shows: `speed` times as fast,
/// with pauses cut to `quiet`.
fn times(day: &Day, asked: &Asked) -> Vec<u64> {
    let step = 1000. * asked.speed / asked.rate as f64;
    let (mut times, mut at) = (Vec::new(), 0.);
    let mut busy = day.busy.iter().copied().peekable();
    let mut last = 0;
    while at <= day.end as f64 {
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

pub(super) fn film(folders: &Folders, asked: &Asked) -> Result<String, String> {
    let out = asked.out.as_ref().ok_or("say where: --out FILE.mp4")?;
    if out.exists() {
        return Err(format!("{} is already there", out.display()));
    }
    let since = Instant::now();
    let mut player = open(folders, asked)?;
    let times = times(player.day(), asked);
    player.go_to(times.first().copied().unwrap_or_default())?;
    player.settle()?;
    let opened = since.elapsed();
    let mut last = player.picture()?;
    let size = (last.width() / 2 * 2, last.height() / 2 * 2);
    let (send, pictures) = mpsc::sync_channel::<RgbaImage>(WAITING);
    let (path, rate) = (out.clone(), asked.rate);
    let encoder = std::thread::spawn(move || {
        let mut movie = Movie::new(&path, (size.0 as usize, size.1 as usize), rate)?;
        while let Ok(mut picture) = pictures.recv() {
            if (picture.width(), picture.height()) != size {
                picture = fitted(&picture, size);
            }
            for pixel in picture.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            movie.add(&picture)?;
        }
        movie.finish()
    });
    let (mut alike, mut missing) = (0, 0);
    let mut ring: Option<(u64, usize)> = None;
    let ring_length = (RING.as_secs_f64() * asked.rate as f64).max(1.);
    for (index, at) in times.iter().enumerate() {
        if player.go_to(*at)? {
            last = player.picture()?;
        } else {
            alike += 1;
        }
        missing = missing.max(player.missing);
        if let Some(clicked) = player.clicked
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
    encoder.join().map_err(|_| "the encoder failed")??;
    let (took, size) = (
        since.elapsed(),
        fs::metadata(out).map_or(0, |file| file.len()),
    );
    let count = times.len();
    Ok(format!(
        "{}: {:.1} s of film for {:.1} s of log, {:.1} MB\n\
         made in {:.1} s (opening {:.1}): views {:.1}, {} frames {:.1}, pictures {:.1}\n\
         {count} pictures, {alike} same as the one before; {missing} messages without their text",
        out.display(),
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

/// `picture` in the middle of one of another size.
fn fitted(picture: &RgbaImage, (width, height): (u32, u32)) -> RgbaImage {
    let part = (width as f32 / picture.width() as f32).min(height as f32 / picture.height() as f32);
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
        let was = image::open(asked.folder.join(name)).map_err(|error| error.to_string())?;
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
            player.missing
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
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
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
            Event::Start { .. } | Event::Look(_) => "window".to_owned(),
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

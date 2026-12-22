//! One GPUI window. The portable layout owns every hit, raise and drag.
// keep-sorted start
#[path = "meridian/mount.rs"]
mod mount;
#[path = "meridian/session.rs"]
mod session;
#[path = "meridian/shelf.rs"]
mod shelf;
#[path = "meridian/sound.rs"]
mod sound;
#[cfg(test)]
#[path = "meridian/tests.rs"]
mod tests;
#[path = "meridian/transfer.rs"]
mod transfer;
// keep-sorted end

use {
    meridian_layout::{Layout, Point, Rect, ScreenId, WindowId},
    moonframe::{Data, Handle, Moonframe, Native, moonframe_core::SHELL},
    moonframe_desktop::{Error, ShelfItemId},
    std::{path::PathBuf, process::ExitCode},
};

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/meridian")
}

fn main() -> ExitCode {
    Moonframe::new("meridian")
        .title("Meridian")
        .app_id("dev.moonframe.meridian")
        .app_dir(directory())
        .native("meridian", || {
            let mut desk = Desk::new();
            match std::env::var("MERIDIAN_START").as_deref() {
                Ok("studio") => desk.cycle(),
                Ok("split") => desk.peek(),
                _ => {},
            }
            desk
        })
        .run()
}

const ART: ScreenId = ScreenId(1);
const SOUND: ScreenId = ScreenId(2);
const BAR: i32 = 34;
const TAB: i32 = 30;

struct Desk {
    layout: Layout,
    project: session::Project,
    carry: Option<transfer::Carry>,
    ticket: u32,
    note_home: Option<Point>,
    moving: Option<(WindowId, Point)>,
    pulling: bool,
    sound: sound::Deck,
    tray: Option<shelf::Tray>,
    controls: Option<mount::Controls>,
    pinned: bool,
    collapsed: bool,
    storage: Option<PathBuf>,
    menu: &'static str,
    notice: &'static str,
}

fn number(m: &Data, key: &str) -> i32 {
    m.get(key)
        .and_then(Data::as_f64)
        .unwrap_or_default()
        .round()
        .clamp(-65536., 65536.) as i32
}

fn int(n: i32) -> Data {
    i64::from(n).into()
}

impl Desk {
    fn new() -> Self {
        let mut layout = Layout::new(Rect::new(0, 0, 1180, 780));
        layout.add_screen(ART);
        layout.add_screen(SOUND);
        let mut desk = Self {
            layout,
            project: session::Project::default(),
            carry: None,
            ticket: 1,
            note_home: None,
            moving: None,
            pulling: false,
            sound: sound::Deck::default(),
            tray: None,
            controls: None,
            pinned: false,
            collapsed: false,
            storage: None,
            menu: "",
            notice: "",
        };
        if desk.restart().is_err() {
            desk.notice = "Studio offline · Retry in Launch";
        }
        desk.arrange();
        desk.layout.focus(WindowId(1));
        desk
    }

    // Initial composition and explicit Arrange. Resizing preserves moved origins.
    fn frames(&self) -> [(ScreenId, WindowId, Rect); 6] {
        let Rect { width, height, .. } = self.layout.output();
        let gap = (width / 44).clamp(12, 34);
        let top = BAR + gap;
        let h = (height - top - gap).max(460);
        let w = (width - gap * 3).max(670);
        let left = (w * 56 / 100).min(h + 68);
        let right = w - left;
        let x = left + gap * 2;
        let gallery = (h * 65 / 100).min(right * 4 / 5 + 96);
        let track = (h * 49 / 100).clamp(214, 360);
        let deck = w * 66 / 100;
        [
            (ART, WindowId(1), Rect::new(gap, top, left, h)),
            (ART, WindowId(2), Rect::new(x, top, right, gallery)),
            (
                ART,
                WindowId(3),
                Rect::new(x, top + gallery + gap, right, h - gallery - gap),
            ),
            (SOUND, WindowId(4), Rect::new(gap, top, deck, track)),
            (
                SOUND,
                WindowId(5),
                Rect::new(deck + gap * 2, top, w - deck, track),
            ),
            (
                SOUND,
                WindowId(6),
                Rect::new(gap, top + track + gap, w + gap, h - track - gap),
            ),
        ]
    }

    fn arrange(&mut self) {
        self.moving = None;
        self.note_home = None;
        for (screen, id, rect) in self.frames() {
            if self.layout.window_rect(id).is_some() {
                self.layout.set_window_rect(id, rect);
            } else {
                self.layout.add_window(screen, id, rect);
            }
        }
    }

    fn clamp(&self, rect: Rect, p: Point) -> Point {
        let out = self.layout.output();
        Point::new(
            p.x.clamp(0, (out.width - rect.width).max(0)),
            p.y.clamp(BAR, (out.height - TAB).max(BAR)),
        )
    }

    fn resize(&mut self, w: i32, h: i32) -> bool {
        if w < 1 || h < 1 {
            return false;
        }
        let split = self.layout.dragging() && !self.pulling;
        let old = self.frames();
        if !self.layout.resize_output(Rect::new(0, 0, w, h)) {
            return false;
        }
        self.return_note();
        let keyboard = self.carry.is_some_and(transfer::Carry::keyboard);
        self.retire();
        self.pulling = false;
        self.moving = None;
        for ((_, id, mut rect), (_, _, base)) in self.frames().into_iter().zip(old) {
            if let Some(saved) = self.layout.window_rect(id).filter(|r| *r != base) {
                let p = self.clamp(rect, Point::new(saved.x, saved.y));
                rect.x = p.x;
                rect.y = p.y;
            }
            self.layout.set_window_rect(id, rect);
        }
        if split {
            self.peek();
            if keyboard {
                self.pickup_key();
            }
        }
        true
    }

    fn return_note(&mut self) {
        if let Some(home) = self.note_home.take() {
            self.layout.move_window(WindowId(3), home);
        }
    }

    fn cancel(&mut self) {
        self.return_note();
        self.pulling = false;
        self.moving = None;
        self.layout.cancel_drag();
    }

    fn cycle(&mut self) {
        self.cancel();
        self.layout.rotate_next();
        self.layout
            .focus(WindowId(if self.layout.front() == Some(ART) {
                1
            } else {
                4
            }));
    }

    // A latched M01 gesture gives the mouse back for working in both screens.
    fn peek(&mut self) {
        self.cancel();
        self.layout.begin_drag(0);
        self.layout.drag_to(self.layout.output().height * 47 / 100);
        // Keep the actual editor mounted while the divider would clip it.
        // Its temporary position is never a saved layout change.
        let id = WindowId(3);
        let out = self.layout.output();
        let height = out.height - self.layout.offset_y();
        if self.layout.front() == Some(ART)
            && self.layout.focused() == Some(id)
            && let Some(r) = self.layout.window_rect(id)
            && r.y + r.height > height
        {
            self.note_home = Some(Point::new(r.x, r.y));
            self.layout
                .move_window(id, Point::new(26, (height - r.height - 12).max(BAR)));
        }
    }

    fn restore(&mut self, storage: Option<PathBuf>) {
        self.pinned = storage.as_deref().is_some_and(mount::restore);
        self.storage = storage;
        self.open_owner(ART, true);
        self.open_owner(SOUND, true);
    }

    fn studio(&self) -> &str {
        self.tray
            .as_ref()
            .and_then(shelf::Tray::instance)
            .unwrap_or("")
    }

    fn disconnect_studio(&mut self) -> Result<(), Error> {
        // The deck owns the output stream. Dropping it stops playback even
        // when reacquiring the recorder fails. Keep the slot and layout.
        if let Some(view) = self.controls.take() {
            view.close();
        }
        self.forget_studio();
        self.sound = sound::Deck::default();
        self.collapsed = false;
        self.menu = "";
        if let Some(tray) = &mut self.tray {
            tray.stop()?;
        }
        Ok(())
    }

    fn restart(&mut self) -> Result<(), Error> {
        self.disconnect_studio()?;
        if self.tray.is_none() {
            self.tray = Some(shelf::Tray::new()?);
        }
        self.tray.as_mut().ok_or(Error::Unavailable)?.start()?;
        self.open_owner(SOUND, false);
        self.save_screen(SOUND);
        Ok(())
    }

    fn pin(&mut self, pinned: bool) -> Result<(), Error> {
        if pinned && self.controls.is_none() {
            self.controls = Some(self.tray.as_ref().ok_or(Error::Unavailable)?.connect()?);
        } else if !pinned && let Some(view) = self.controls.take() {
            view.close();
        }
        self.collapsed = false;
        if self.pinned != pinned {
            self.pinned = pinned;
            if let Some(dir) = &self.storage
                && mount::save(dir, pinned).is_err()
            {
                self.notice = "Layout could not be saved";
            }
        }
        Ok(())
    }

    fn shelf_action(&mut self, action: &str, m: &Data) -> Result<(), Error> {
        let tray = self.tray.as_ref().ok_or(Error::Unavailable)?;
        if action == "stage" {
            if !self
                .layout
                .visible_windows(SOUND)
                .any(|w| w.id == WindowId(4))
            {
                return Err(Error::Denied);
            }
            tray.stage(self.sound.track())?;
            self.menu = "shelf";
            return Ok(());
        }
        let item = ShelfItemId::new(m.get("item").and_then(Data::as_str).ok_or(Error::Invalid)?)?;
        if action == "remove" {
            return tray.remove(&item);
        }
        if self.layout.front() != Some(ART) {
            return Err(Error::Denied);
        }
        tray.load(&item, &mut self.sound)?;
        self.menu = "";
        self.pin(true)
    }

    fn launch(&mut self, id: WindowId) -> bool {
        let Some((screen, ..)) = self.frames().into_iter().find(|(_, w, _)| *w == id) else {
            return false;
        };
        self.cancel();
        if self.layout.front() != Some(screen) {
            self.layout.rotate_next();
        }
        // A moved tab can be reachable while all its content is off screen.
        if let Some(rect) = self.layout.window_rect(id) {
            let origin = Point::new(
                rect.x,
                rect.y
                    .min((self.layout.output().height - rect.height).max(BAR)),
            );
            self.layout.move_window(id, origin);
        }
        self.layout.focus(id);
        self.menu = "";
        true
    }

    // Test the exposed part of the tool, excluding its tab and higher windows.
    fn exposed(&self, screen: ScreenId, id: WindowId, height: i32) -> bool {
        let mut windows = self.layout.visible_windows(screen);
        let Some(w) = windows.find(|w| w.id == id) else {
            return false;
        };
        let body = Rect::new(w.rect.x, w.rect.y + TAB, w.rect.width, height);
        let Some(area) = w.clip.intersection(body) else {
            return false;
        };
        let mut covers = windows.filter_map(|higher| higher.clip.intersection(area));
        let Some(first) = covers.next() else {
            return true;
        };
        if first == area {
            return false;
        }
        // All pieces lie inside the clipped output. Subtract each cover from
        // the remaining pieces, keeping four disjoint margins at most per cut.
        let mut pieces = vec![area];
        for cover in std::iter::once(first).chain(covers) {
            for i in (0..pieces.len()).rev() {
                let Some(cut) = pieces[i].intersection(cover) else {
                    continue;
                };
                let rect = pieces.swap_remove(i);
                let bottom = cut.y + cut.height;
                let right = cut.x + cut.width;
                pieces.extend(
                    [
                        Rect::new(rect.x, rect.y, rect.width, cut.y - rect.y),
                        Rect::new(rect.x, bottom, rect.width, rect.y + rect.height - bottom),
                        Rect::new(rect.x, cut.y, cut.x - rect.x, cut.height),
                        Rect::new(right, cut.y, rect.x + rect.width - right, cut.height),
                    ]
                    .into_iter()
                    .filter(|piece| !piece.is_empty()),
                );
            }
            if pieces.is_empty() {
                return false;
            }
        }
        true
    }

    fn mounted_visible(&self) -> bool {
        !self.collapsed && self.controls.is_some() && self.exposed(ART, WindowId(2), mount::HEIGHT)
    }

    fn poll(&mut self) -> bool {
        if !self.sound.poll() {
            return false;
        }
        // Only an uninterrupted tick can retain the current buttons. End of
        // stream, failure and every explicit transport change get fresh ones.
        self.sync(self.sound.playing())
            || self.exposed(SOUND, WindowId(4), self.layout.output().height)
    }

    fn sync(&mut self, progress_only: bool) -> bool {
        let visible = self.mounted_visible();
        let Some(view) = &mut self.controls else {
            return false;
        };
        match view.update(&self.sound, visible, progress_only) {
            Ok(changed) => changed,
            Err(_) => {
                self.controls = None;
                self.notice = "Reconnect recorder";
                visible
            },
        }
    }

    fn event(&mut self, m: &Data) -> bool {
        let before = self.notice;
        let carrying = self.carry.is_some();
        let moving = self.moving;
        let pulling = self.pulling;
        if !self.handle(m) && before == self.notice && carrying == self.carry.is_some() {
            return false;
        }
        if self.storage.is_some() {
            self.checkpoint_event(m, moving, pulling, carrying);
        }
        self.sync(false);
        true
    }

    fn handle(&mut self, m: &Data) -> bool {
        let action = m.get("action").and_then(Data::as_str);
        // A delayed callback must never attach to a replacement recorder,
        // including a Connect click captured before the restart.
        let studio = m.get("studio").and_then(Data::as_str);
        if studio.is_some_and(|id| id != self.studio()) {
            return false;
        }
        if let Some(op @ ("pickup" | "drag-clip" | "drop-play" | "drop-pin")) = action {
            return self.transfer(op, m);
        }
        if self.carry.is_some() {
            match action {
                Some("cancel") => {
                    self.retire();
                    return true;
                },
                Some(
                    "restart" | "cycle" | "peek" | "launch" | "arrange" | "next-clip" | "sound"
                    | "launcher" | "shelf" | "pointer",
                ) => self.retire(),
                Some("resize" | "focus") => {},
                _ => return false,
            }
        }
        match action {
            Some("next-clip")
                if studio.is_some_and(|s| !s.is_empty())
                    && self.menu.is_empty()
                    && self
                        .layout
                        .visible_windows(SOUND)
                        .any(|w| w.id == WindowId(5)) =>
            {
                self.sound
                    .select((self.sound.track() + 1) % sound::NAMES.len());
            },
            Some("restart") if studio.is_some() => {
                self.notice = match self.restart() {
                    Ok(()) => "Studio restarted · Playback stopped",
                    Err(_) => "Studio offline · Retry in Launch",
                };
            },
            Some("sound" | "stage" | "pin" | "collapse" | "transport")
                if studio.is_none_or(str::is_empty) =>
            {
                return false;
            },
            Some("close") if studio.is_none() => return false,
            Some("resize") => {
                // Luau has taken its initial state by the first measurement.
                self.release_seed();
                return self.resize(number(m, "width"), number(m, "height"));
            },
            Some("launcher" | "shelf") => {
                let next = if action == Some("launcher") {
                    "launcher"
                } else {
                    "shelf"
                };
                self.menu = if self.menu == next {
                    ""
                } else {
                    next
                };
                self.notice = "";
            },
            Some("dismiss") | Some("cancel")
                if !self.menu.is_empty() || !self.notice.is_empty() =>
            {
                self.menu = "";
                self.notice = "";
            },
            Some("launch") => return self.launch(WindowId(number(m, "id") as u64)),
            Some(op @ ("stage" | "load" | "remove")) => {
                self.notice = "";
                if self.shelf_action(op, m).is_err() {
                    self.notice = "Recording unavailable";
                }
            },
            Some(op @ ("pin" | "close")) => {
                self.notice = "";
                if self.pin(op == "pin").is_err() {
                    self.notice = "Recorder unavailable";
                }
            },
            Some("collapse") if self.controls.is_some() => self.collapsed = !self.collapsed,
            Some("transport") => {
                let Some(view) = &mut self.controls else {
                    return false;
                };
                return view.dispatch(m, &mut self.sound).is_ok();
            },
            Some("cycle") => {
                self.menu = "";
                self.cycle();
            },
            Some("arrange") => self.arrange(),
            Some("cancel") => self.cancel(),
            Some("peek") if self.layout.dragging() => self.cancel(),
            Some("peek") => self.peek(),
            Some("focus" | "proof") => {
                let id = number(m, "id");
                if let Some(value) = m.get("draft").and_then(Data::as_str) {
                    if id == 6 && studio.is_none() {
                        return false;
                    }
                    self.save_note(id, value);
                }
                if (action == Some("proof") || matches!(id, 1 | 2)) && m.get("proof").is_some() {
                    self.project.print = number(m, "proof").clamp(1, 6);
                    self.project.zoom = m.get("zoom").and_then(Data::as_bool).unwrap_or(false);
                    self.save_screen(ART);
                }
                return action == Some("proof") || self.layout.focus(WindowId(id as u64));
            },
            Some("sound") => {
                if !self
                    .layout
                    .visible_windows(SOUND)
                    .any(|w| w.id == WindowId(number(m, "id") as u64))
                {
                    return false;
                }
                if m.get("shortcut").and_then(Data::as_bool) != Some(true)
                    && (m.get("op").and_then(Data::as_str) != Some("track")
                        || self.layout.focused() != Some(WindowId(3)))
                {
                    self.layout.focus(WindowId(number(m, "id") as u64));
                }
                self.sound.command(m);
            },
            Some("pointer") => return self.pointer(m),
            _ => return false,
        }
        true
    }

    fn pointer(&mut self, m: &Data) -> bool {
        if m.get("button").and_then(Data::as_str) != Some("left") {
            return false;
        }
        let dy = number(m, "dy");
        match m.get("phase").and_then(Data::as_str) {
            Some("down") => {
                self.moving = None;
                let coord = |origin, fraction, dimension| {
                    let ratio = m
                        .get(fraction)
                        .and_then(Data::as_f64)
                        .unwrap_or(0.)
                        .clamp(0., 1.);
                    number(m, origin) + (ratio * f64::from(number(m, dimension))).floor() as i32
                };
                let Some(hit) = self.layout.hit_test(Point::new(
                    coord("originX", "x", "width"),
                    coord("originY", "y", "height"),
                )) else {
                    return false;
                };
                if hit.screen_local.y < BAR && Some(hit.screen) == self.layout.front() {
                    // Re-grab a latched split without jumping at the new anchor.
                    self.return_note();
                    let offset = self.layout.offset_y();
                    self.layout.cancel_drag();
                    self.layout.begin_drag(-offset);
                    self.layout.drag_to(0);
                    self.pulling = true;
                    return true;
                }
                let Some(id) = hit.window else {
                    return self.layout.clear_focus();
                };
                if hit.window_local.is_some_and(|p| p.y < TAB)
                    && let Some(r) = self.layout.window_rect(id)
                {
                    self.moving = Some((id, Point::new(r.x, r.y)));
                }
                self.layout.focus(id)
            },
            Some(phase @ ("move" | "up")) => {
                let up = phase == "up";
                if self.pulling {
                    let changed = self.layout.drag_to(dy);
                    if up {
                        self.pulling = false;
                        self.layout.release_drag();
                        return true;
                    }
                    return changed;
                }
                let Some((id, origin)) = self.moving else {
                    return false;
                };
                if up {
                    self.moving = None;
                }
                let Some(r) = self.layout.window_rect(id) else {
                    return false;
                };
                let mut p = self.clamp(r, Point::new(origin.x + number(m, "dx"), origin.y + dy));
                // Never lose a captured tab behind the other screen.
                if let Some(s) = self
                    .layout
                    .visible_screens()
                    .find(|s| self.layout.visible_windows(s.id).any(|w| w.id == id))
                {
                    p.y = p.y.min((s.clip.height - TAB).max(origin.y));
                }
                if id == WindowId(3) && p != origin {
                    self.note_home = None;
                }
                self.layout.move_window(id, p) || up
            },
            _ => false,
        }
    }

    // Capture the same messages as a user, in an isolated in-memory session.
    fn capture(&mut self) {
        match std::env::var("MERIDIAN_START").as_deref() {
            Ok("carry") => {
                self.layout.focus(WindowId(3));
                self.sound.select(1);
                self.peek();
                self.pickup_key();
            },
            Ok("launcher") => self.menu = "launcher",
            Ok(mode @ ("shelf" | "mounted" | "restart")) => {
                let studio = Data::from(self.studio());
                self.peek();
                self.event(&Data::map([
                    ("action", "sound".into()),
                    ("studio", studio.clone()),
                    ("id", int(5)),
                    ("op", "track".into()),
                    ("track", int(2)),
                ]));
                self.event(&Data::map([
                    ("action", "stage".into()),
                    ("studio", studio.clone()),
                ]));
                if mode != "shelf" {
                    self.cancel();
                    let items = self.tray.as_ref().map(shelf::Tray::snapshot);
                    if let Some(Data::List(items)) = items
                        && let Some(id) = items.first().and_then(|item| item.get("item"))
                    {
                        self.event(&Data::map([
                            ("action", "load".into()),
                            ("item", id.clone()),
                        ]));
                        self.event(&Data::map([("action", "focus".into()), ("id", int(3))]));
                        if mode == "restart" {
                            self.event(&Data::map([
                                ("action", "restart".into()),
                                ("studio", studio),
                            ]));
                        }
                    }
                }
            },
            _ => {},
        }
    }

    fn snapshot(&self) -> Data {
        let l = &self.layout;
        let screens = l
            .visible_screens()
            .map(|s| {
                let windows = l
                    .visible_windows(s.id)
                    .map(|w| {
                        Data::map([
                            ("id", Data::Integer(w.id.0 as i64)),
                            ("focused", (l.focused() == Some(w.id)).into()),
                            ("x", int(w.local.x)),
                            ("y", int(w.local.y)),
                            ("width", int(w.local.width)),
                            ("height", int(w.local.height)),
                        ])
                    })
                    .collect();
                Data::map([
                    ("art", (s.id == ART).into()),
                    ("top", int(s.clip.y)),
                    ("height", int(s.clip.height)),
                    ("windows", Data::List(windows)),
                ])
            })
            .collect();
        Data::map([
            ("art", (l.front() == Some(ART)).into()),
            ("offset", int(l.offset_y())),
            ("screens", Data::List(screens)),
            ("width", int(l.output().width)),
            ("height", int(l.output().height)),
            ("bar", int(BAR)),
            ("tab", int(TAB)),
            ("split", l.dragging().into()),
            ("pulling", self.pulling.into()),
            ("studio", self.studio().into()),
            ("seed", self.seed()),
            ("ticket", Data::Integer(self.ticket as i64)),
            (
                "carry",
                self.carry.map_or(Data::Nil, transfer::Carry::snapshot),
            ),
            ("sound", self.sound.snapshot()),
            (
                "tracks",
                Data::List(sound::NAMES.iter().map(|name| Data::from(*name)).collect()),
            ),
            ("menu", self.menu.into()),
            ("notice", self.notice.into()),
            (
                "items",
                self.tray
                    .as_ref()
                    .map_or_else(|| Data::List(vec![]), shelf::Tray::snapshot),
            ),
            ("pinned", self.pinned.into()),
            ("connected", self.controls.is_some().into()),
            ("toolHeight", int(mount::HEIGHT)),
            (
                "tool",
                self.controls
                    .as_ref()
                    .filter(|_| self.mounted_visible())
                    .map_or(Data::Nil, mount::Controls::snapshot),
            ),
        ])
    }
}

impl Native for Desk {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        if std::env::var_os("MOONFRAME_CAPTURE").is_none() {
            self.restore(mount::folder());
        } else {
            self.capture();
        }
        host.publish(self.snapshot());
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.sound.playing()
    }

    fn tick(&mut self, host: &Handle) {
        if self.poll() {
            host.publish(self.snapshot());
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, m: Data) {
        if from == SHELL && self.event(&m) {
            host.publish(self.snapshot());
        }
    }
}

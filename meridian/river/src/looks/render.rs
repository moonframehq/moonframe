//! Manage and render sequences: sizes and focus first, then pictures.
//!
//! Moving, raising and pulling only place surfaces that are already drawn.
//! A picture is painted again only when the look returns another drawing.

use {
    super::{
        canvas::Canvas,
        desk::{Backdrop, Client, Desk, PendingLook, Place},
        loader::{Done, Loader, QueueState},
        model::Stack,
        protocol::*,
    },
    meridian_layout::Rect,
    meridian_look::{
        App, Drawing, Frame, Look, Painted, Painter, PanelInfo, ScreenInfo, Tab, WindowInfo,
    },
    std::{
        collections::{HashMap, HashSet},
        path::Path,
        time::Instant,
    },
    wayland_client::QueueHandle,
};

/// What painting needs, borrowed apart from the surfaces being painted.
struct Brush<'a> {
    painter: &'a mut Painter,
    loader: &'a mut Loader,
    look: &'a Look,
    shm: &'a wl_shm::WlShm,
    qh: &'a QueueHandle<Desk>,
}

impl Brush<'_> {
    /// Paint and commit when the drawing is new. `sync` runs before a commit.
    /// Returns `false` if painting failed or was deferred waiting on missing images.
    fn paint(
        &mut self,
        what: &str,
        canvas: &mut Canvas,
        drawing: Result<Drawing, meridian_look::Error>,
        size: (i32, i32),
        sync: impl FnOnce(&Canvas),
    ) -> bool {
        let start = Instant::now();
        let drawing = match drawing {
            Ok(drawing) => drawing,
            Err(err) => {
                println!("look failed: {err}");
                return false;
            },
        };
        if !canvas.dirty && canvas.size == size && canvas.drawing == drawing {
            return true;
        }
        let Painted {
            picture,
            missing,
            stale,
        } = match self
            .painter
            .paint_cached(self.look.folder(), &drawing, size, canvas.origin)
        {
            Ok(result) => result,
            Err(err) => {
                canvas.clear_wait();
                println!("look failed: {err}");
                return false;
            },
        };
        let mut waiting = HashSet::new();
        let mut overflow = false;
        let mut failed = false;
        for src in &missing {
            match self.loader.request_image(self.look.folder(), src) {
                QueueState::Pending => {
                    waiting.insert(src.clone());
                },
                QueueState::Full => overflow = true,
                QueueState::Failed => failed = true,
            }
        }
        for src in &stale {
            let _ = self.loader.request_image(self.look.folder(), src);
        }
        // Keep an already-shown good picture intact until replacement images load.
        if !missing.is_empty() && canvas.size != (0, 0) {
            if failed {
                canvas.clear_wait();
            } else {
                canvas.wait_for(
                    waiting,
                    overflow,
                    &drawing,
                    self.look.folder(),
                    self.painter,
                );
            }
            return false;
        }
        // Once synchronised, a commit must follow, so prepare the memory first.
        match canvas.buffer(self.shm, picture, self.painter, self.qh) {
            Ok(buffer) => {
                if failed || (waiting.is_empty() && !overflow) {
                    canvas.clear_wait();
                } else {
                    canvas.wait_for(
                        waiting,
                        overflow,
                        &drawing,
                        self.look.folder(),
                        self.painter,
                    );
                }
                canvas.drawing = drawing;
                canvas.size = size;
                canvas.dirty = false;
                sync(canvas);
                canvas.show(&buffer, size);
                let took = start.elapsed().as_micros();
                println!("paint {what} {}x{} us={took}", size.0, size.1);
                true
            },
            Err(err) => {
                println!("paint {what} failed: {err}");
                false
            },
        }
    }
}

impl Desk {
    pub fn manage(&mut self) {
        let Some(&(_, output)) = self.outputs.first() else {
            return;
        };
        let output = Rect::new(0, 0, output.width, output.height);
        if output.width <= 0 || output.height <= 0 {
            return;
        }
        if self.model.output() != output {
            self.model.resize_output(output);
            // Apps start once there is a screen to place them on.
            for i in std::mem::take(&mut self.starting) {
                self.launch(i);
            }
        }
        let new: Vec<u64> = self
            .clients
            .iter()
            .filter(|c| !c.placed)
            .map(|c| c.id)
            .collect();
        for id in new {
            if let Some(client) = self.client(id) {
                client.window.use_ssd();
                client
                    .window
                    .set_capabilities(window::Capabilities::Maximize);
            }
            self.place(id);
        }
        self.act();
        for client in &mut self.clients {
            let Some(stack) = self.model.stack_of(client.id) else {
                continue;
            };
            // Hidden tabs take the frame's size when they are shown.
            if stack.window() != client.id {
                continue;
            }
            let Some(rect) = self.model.rect(stack.id) else {
                continue;
            };
            let size = self.model.content(rect);
            let waiting = client.proposed.is_some();
            if client.proposed != Some(size) && (waiting || client.actual != Some(size)) {
                client.window.propose_dimensions(size.0, size.1);
                client.proposed = Some(size);
            }
        }
        let focus = self.model.focused_window();
        if self.focus != Some(focus) {
            self.focus = Some(focus);
            let window = focus.and_then(|id| self.client(id)).map(|c| &c.window);
            for seat in &self.seats {
                match window {
                    Some(window) => seat.focus_window(window),
                    None => seat.clear_focus(),
                }
            }
            println!("focus {focus:?}");
        }
    }

    pub fn render(&mut self, qh: &QueueHandle<Self>) {
        let out = self.model.output();
        if self.outputs.is_empty() || out.width <= 0 {
            return;
        }
        // An app may take another size than asked, such as whole text rows.
        let resizing = self.resizing();
        for client in &self.clients {
            if let (None, Some(actual), Some(stack)) = (
                client.proposed,
                client.actual,
                self.model.stack_of(client.id),
            ) {
                let id = stack.id;
                if stack.window() == client.id && resizing != Some(id) {
                    self.model.resize(id, actual);
                }
            }
        }
        if self.cursor.dirty {
            self.paint_cursor(qh);
        }
        self.paint_panel(qh);
        self.paint_screens(qh);
        self.paint_frames(qh);
        self.arrange();
    }

    /// Check that a replacement look can draw every part before swapping it in,
    /// and collect the picture names its drawings reference so they decode first.
    pub fn verify_look(&self, candidate: &Look) -> Result<Vec<String>, meridian_look::Error> {
        let mut seen = HashSet::new();
        let mut images = Vec::new();
        let mut collect = |drawing: &Drawing| {
            for src in drawing.image_names() {
                if seen.insert(src.clone()) {
                    images.push(src);
                }
            }
        };
        let (_, _, cursor) = candidate.cursor()?;
        collect(&cursor);
        let (_, _, panel) = candidate.panel(&self.panel_info())?;
        collect(&panel);
        for i in 0..self.config.screens.len() {
            let mut info = self.screen_info(i);
            if info.width <= 0 || info.height <= 0 {
                (info.width, info.height) = (1280, 720);
            }
            let screen = candidate.screen(&info)?;
            collect(&screen);
        }
        let names = self.names();
        let focus = self.model.focused_window();
        let mut checked_window = false;
        for (screen, _) in self.model.screens() {
            for (stack, _) in self.model.frames(screen) {
                if let Some(info) = self.window_info(stack, &names, focus, candidate.frame) {
                    let frame = candidate.window(&info)?;
                    collect(&frame);
                    checked_window = true;
                }
            }
        }
        if !checked_window {
            let sample = WindowInfo {
                width: 400,
                height: 300,
                focused: true,
                tabs: vec![Tab {
                    title: "Window".into(),
                    app: String::new(),
                    active: true,
                }],
            };
            let frame = candidate.window(&sample)?;
            collect(&frame);
        }
        Ok(images)
    }

    /// Process completed off-thread look loads and picture decodes.
    /// Returns `true` if any visible surface needs a new render sequence.
    pub fn finish_work(&mut self, qh: &QueueHandle<Self>) -> bool {
        let mut redraw_visible = false;
        let mut redraw_cursor = false;
        let visible_screens: Vec<usize> = self
            .model
            .screens()
            .into_iter()
            .map(|(id, _)| id.0 as usize)
            .collect();
        for done in self.loader.drain() {
            match done {
                Done::LookSources { id, name, result } => {
                    if id != self.loader.look_job() {
                        continue;
                    }
                    let sources = match result {
                        Ok(sources) => sources,
                        Err(err) => {
                            println!("look {name} failed: {err}");
                            continue;
                        },
                    };
                    let candidate = match Look::from_sources(sources) {
                        Ok(look) => look,
                        Err(err) => {
                            println!("look {name} failed: {err}");
                            continue;
                        },
                    };
                    let images = match self.verify_look(&candidate) {
                        Ok(images) => images,
                        Err(err) => {
                            println!("look {name} failed: {err}");
                            continue;
                        },
                    };
                    if images.is_empty() {
                        self.apply_look(name, candidate, Vec::new(), qh);
                        redraw_visible = true;
                    } else {
                        self.loader.stage_images(id, candidate.folder(), images);
                        self.pending_look = Some(PendingLook {
                            id,
                            name,
                            look: candidate,
                        });
                    }
                },
                Done::StagedImages { id, result } => {
                    if !self.pending_look.as_ref().is_some_and(|p| p.id == id) {
                        continue;
                    }
                    let Some(pending) = self.pending_look.take() else {
                        continue;
                    };
                    match result {
                        Ok(decoded) => {
                            self.apply_look(pending.name, pending.look, decoded, qh);
                            redraw_visible = true;
                        },
                        Err(err) => println!("look {} failed: {err}", pending.name),
                    }
                },
                Done::Image {
                    folder,
                    src,
                    result,
                } => match result {
                    Ok(image) => {
                        let size = image.data().len();
                        let changed = self.painter.insert_image(&folder, &src, image);
                        if folder != self.look.folder() {
                            continue;
                        }
                        for (i, backdrop) in self.backdrops.iter_mut().enumerate() {
                            if ready_for(
                                &mut backdrop.canvas,
                                &folder,
                                &src,
                                size,
                                changed,
                                &self.painter,
                            ) {
                                backdrop.drawn = None;
                                backdrop.canvas.dirty = true;
                                if visible_screens.contains(&i) {
                                    redraw_visible = true;
                                }
                            }
                        }
                        for client in &mut self.clients {
                            if let Some((canvas, _)) = &mut client.frame
                                && ready_for(canvas, &folder, &src, size, changed, &self.painter)
                            {
                                client.drawn = None;
                                canvas.dirty = true;
                                if client.shown {
                                    redraw_visible = true;
                                }
                            }
                        }
                        if let Some(panel) = &mut self.panel
                            && ready_for(
                                &mut panel.canvas,
                                &folder,
                                &src,
                                size,
                                changed,
                                &self.painter,
                            )
                        {
                            panel.drawn = None;
                            panel.canvas.dirty = true;
                            redraw_visible = true;
                        }
                        if ready_for(
                            &mut self.cursor,
                            &folder,
                            &src,
                            size,
                            changed,
                            &self.painter,
                        ) {
                            self.cursor.dirty = true;
                            redraw_cursor = true;
                        }
                    },
                    Err(err) => {
                        println!("look image {src} failed: {err}");
                        // Drop deferred waits on this broken picture; keep last good surfaces.
                        for backdrop in &mut self.backdrops {
                            drop_wait(&mut backdrop.canvas, &src);
                        }
                        for client in &mut self.clients {
                            if let Some((canvas, _)) = &mut client.frame {
                                drop_wait(canvas, &src);
                            }
                        }
                        if let Some(panel) = &mut self.panel {
                            drop_wait(&mut panel.canvas, &src);
                        }
                        drop_wait(&mut self.cursor, &src);
                    },
                },
            }
        }
        if self.loader.has_image_capacity() {
            for (i, backdrop) in self.backdrops.iter_mut().enumerate() {
                if take_retry(&mut backdrop.canvas) {
                    backdrop.drawn = None;
                    backdrop.canvas.dirty = true;
                    if visible_screens.contains(&i) {
                        redraw_visible = true;
                    }
                }
            }
            for client in &mut self.clients {
                if let Some((canvas, _)) = &mut client.frame
                    && take_retry(canvas)
                {
                    client.drawn = None;
                    canvas.dirty = true;
                    if client.shown {
                        redraw_visible = true;
                    }
                }
            }
            if let Some(panel) = &mut self.panel
                && take_retry(&mut panel.canvas)
            {
                panel.drawn = None;
                panel.canvas.dirty = true;
                redraw_visible = true;
            }
            if take_retry(&mut self.cursor) {
                self.cursor.dirty = true;
                redraw_cursor = true;
            }
        }
        if redraw_cursor {
            self.paint_cursor(qh);
        }
        redraw_visible
    }

    fn screen_info(&self, index: usize) -> ScreenInfo {
        let out = self.model.output();
        ScreenInfo {
            width: out.width,
            height: out.height,
            name: self.config.screens[index].clone(),
            index: index + 1,
            front: self.model.front().0 as usize == index,
            apps: self.apps(Some(index)),
        }
    }

    fn panel_info(&self) -> PanelInfo {
        let front = self.model.front().0 as usize;
        PanelInfo {
            time: self.minute.clone(),
            screens: self.config.screens.clone(),
            front: self.config.screens[front].clone(),
            apps: self.apps(None),
        }
    }

    fn window_info(
        &self,
        stack: &Stack,
        names: &HashMap<u64, String>,
        focus: Option<u64>,
        insets: Frame,
    ) -> Option<WindowInfo> {
        let window = stack.window();
        let actual = self.client(window)?.actual?;
        let tabs = stack
            .members
            .iter()
            .map(|id| Tab {
                title: names.get(id).cloned().unwrap_or_default(),
                app: self
                    .client(*id)
                    .map(|c| c.app_id.clone())
                    .unwrap_or_default(),
                active: *id == window,
            })
            .collect();
        Some(WindowInfo {
            width: actual.0 + insets.left + insets.right,
            height: actual.1 + insets.top + insets.bottom,
            focused: focus == Some(window),
            tabs,
        })
    }

    fn apps(&self, screen: Option<usize>) -> Vec<App> {
        let focus = self.model.focused_window();
        let apps = self.config.apps.iter().enumerate();
        apps.filter(|(_, app)| screen.is_none_or(|s| app.screen == s))
            .map(|(i, app)| App {
                id: app.id.clone(),
                title: app.title.clone(),
                icon: app.icon.clone(),
                running: self.app_running(i).is_some(),
                focused: self
                    .clients
                    .iter()
                    .any(|c| c.app == Some(i) && Some(c.id) == focus),
            })
            .collect()
    }

    fn paint_screens(&mut self, qh: &QueueHandle<Self>) {
        for (id, _) in self.model.screens() {
            self.paint_screen(id.0 as usize, true, qh);
        }
    }

    /// Draw one hidden screen that has no picture yet, and tell if there was.
    pub fn paint_hidden(&mut self, qh: &QueueHandle<Self>) -> bool {
        let ready = self.clients.iter().any(|c| c.actual.is_some());
        let missing = self.backdrops.iter().position(|b| b.drawn.is_none());
        let Some(index) = missing.filter(|_| ready && self.model.output().width > 0) else {
            return false;
        };
        self.paint_screen(index, false, qh);
        true
    }

    /// `sync` shows it together with the current render sequence.
    fn paint_screen(&mut self, index: usize, sync: bool, qh: &QueueHandle<Self>) {
        let info = self.screen_info(index);
        let size = (info.width, info.height);
        let Backdrop {
            canvas,
            shell,
            drawn,
            ..
        } = &mut self.backdrops[index];
        if drawn.as_ref() == Some(&info) {
            return;
        }
        let mut brush = Brush {
            painter: &mut self.painter,
            loader: &mut self.loader,
            look: &self.look,
            shm: &self.shm,
            qh,
        };
        brush.paint("screen", canvas, self.look.screen(&info), size, |canvas| {
            canvas.cover(&self.compositor, size, qh);
            if sync {
                shell.sync_next_commit();
            }
        });
        *drawn = Some(info);
    }

    fn paint_panel(&mut self, qh: &QueueHandle<Self>) {
        let info = self.panel_info();
        let Some(panel) = &mut self.panel else {
            return;
        };
        if panel.drawn.as_ref() == Some(&info) {
            return;
        }
        match self.look.panel(&info) {
            Ok((width, height, drawing)) => {
                if width > 0 && height > 0 {
                    let mut brush = Brush {
                        painter: &mut self.painter,
                        loader: &mut self.loader,
                        look: &self.look,
                        shm: &self.shm,
                        qh,
                    };
                    let shell = &panel.shell;
                    let size = (width, height);
                    if brush.paint("panel", &mut panel.canvas, Ok(drawing), size, |_| {
                        shell.sync_next_commit();
                    }) {
                        (panel.width, panel.height) = (width, height);
                        self.model.side = width;
                    }
                } else {
                    (panel.width, panel.height) = (width, height);
                    self.model.side = width;
                    if panel.canvas.size != (0, 0) {
                        panel.shell.sync_next_commit();
                        panel.canvas.clear();
                    }
                }
            },
            Err(err) => println!("look failed: {err}"),
        }
        panel.drawn = Some(info);
    }

    fn paint_frames(&mut self, qh: &QueueHandle<Self>) {
        let names = self.names();
        let focus = self.model.focused_window();
        let insets = self.model.insets;
        for (screen, _) in self.model.screens() {
            for (stack, _) in self.model.frames(screen) {
                let window = stack.window();
                let Some(info) = self.window_info(stack, &names, focus, insets) else {
                    continue;
                };
                let (width, height) = (info.width, info.height);
                let Some(client) = self.clients.iter_mut().find(|c| c.id == window) else {
                    continue;
                };
                if client.drawn.as_ref() == Some(&info) {
                    continue;
                }
                let (canvas, decoration) = client.frame.get_or_insert_with(|| {
                    let canvas = Canvas::new(&self.compositor, qh);
                    let decoration = client.window.get_decoration_below(&canvas.surface, qh, ());
                    (canvas, decoration)
                });
                let shadow = insets.shadow;
                canvas.origin = (shadow, shadow);
                decoration.set_offset(-insets.left - shadow, -insets.top - shadow);
                let mut brush = Brush {
                    painter: &mut self.painter,
                    loader: &mut self.loader,
                    look: &self.look,
                    shm: &self.shm,
                    qh,
                };
                let size = (width + 2 * shadow, height + 2 * shadow);
                brush.paint("window", canvas, self.look.window(&info), size, |canvas| {
                    canvas.listen(&self.compositor, qh);
                    decoration.sync_next_commit();
                });
                client.drawn = Some(info);
            }
        }
    }

    /// Put every visible surface in its place, back to front.
    fn arrange(&mut self) {
        let insets = self.model.insets;
        let mut places = Vec::new();
        for (screen, y) in self.model.screens() {
            places.push(Place::Screen(screen.0, y));
            for (stack, rect) in self.model.frames(screen) {
                let (x, top) = (rect.x + insets.left, rect.y + insets.top);
                places.push(Place::Window(stack.window(), x, top, y));
            }
        }
        if let Some(panel) = self.panel.as_ref().filter(|p| p.width > 0) {
            places.push(Place::Panel(
                self.model.output().width - panel.width,
                self.model.offset() + self.model.bar,
            ));
        }
        for client in &mut self.clients {
            let seen = places
                .iter()
                .any(|p| matches!(p, Place::Window(id, ..) if *id == client.id));
            client.appear(seen);
        }
        if places == self.placed {
            return;
        }
        let out = self.model.output();
        for place in &places {
            match *place {
                Place::Screen(id, y) => {
                    let node = &self.backdrops[id as usize].node;
                    node.set_position(0, y);
                    node.place_top();
                },
                Place::Window(id, x, y, top) => {
                    if let Some(client) = self.client(id) {
                        client.node.set_position(x, y);
                        client.node.place_top();
                        // Keeps shadows on their own screen while it is pulled.
                        client
                            .window
                            .set_clip_box(-x, top - y, out.width, out.height);
                    }
                },
                Place::Panel(x, y) => {
                    if let Some(panel) = &self.panel {
                        panel.node.set_position(x, y);
                        panel.node.place_top();
                    }
                },
            }
        }
        self.placed = places;
    }

    pub fn paint_cursor(&mut self, qh: &QueueHandle<Self>) {
        let (width, height, drawing) = match self.look.cursor() {
            Ok(cursor) => cursor,
            Err(err) => {
                println!("look failed: {err}");
                return;
            },
        };
        let mut brush = Brush {
            painter: &mut self.painter,
            loader: &mut self.loader,
            look: &self.look,
            shm: &self.shm,
            qh,
        };
        let size = (width, height);
        brush.paint("cursor", &mut self.cursor, Ok(drawing), size, |_| {});
    }
}

fn drop_wait(canvas: &mut Canvas, src: &str) {
    if canvas.waiting.contains(src) {
        canvas.clear_wait();
    }
}

fn take_retry(canvas: &mut Canvas) -> bool {
    if canvas.retry && canvas.waiting.is_empty() {
        canvas.clear_wait();
        return true;
    }
    false
}

fn ready_for(
    canvas: &mut Canvas,
    folder: &Path,
    src: &str,
    size: usize,
    changed: bool,
    painter: &Painter,
) -> bool {
    if canvas.waiting.remove(src) {
        if canvas.counted.insert(src.to_owned()) {
            canvas.needed_bytes = canvas.needed_bytes.saturating_add(size);
        }
        if canvas.needed_bytes > painter.image_limit() {
            println!("look failed: drawing pictures exceed the memory limit");
            canvas.clear_wait();
            return false;
        }
        if canvas.waiting.is_empty() {
            canvas.clear_wait();
            return true;
        }
        return false;
    }
    if !canvas.waiting.is_empty() || canvas.retry {
        return false;
    }
    changed
        && canvas.drawing.uses_image(src)
        && !painter.images_exceed_limit(folder, &canvas.drawing.image_names())
}

impl Client {
    fn appear(&mut self, seen: bool) {
        if seen && !self.shown {
            self.window.show();
        } else if !seen && self.shown {
            self.window.hide();
        }
        self.shown = seen;
    }

    pub fn destroy(self) {
        if let Some((canvas, decoration)) = self.frame {
            decoration.destroy();
            canvas.surface.destroy();
        }
        self.node.destroy();
        self.window.destroy();
    }
}

//! Hand pictures to the compositor through shared memory.

use {
    super::{
        Desk,
        protocol::{
            wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_shm, wl_surface::WlSurface,
        },
    },
    meridian_look::{Drawing, Painter, Pixmap},
    rustix::fs::{MemfdFlags, memfd_create},
    std::{collections::HashSet, fs::File, io::Write, os::fd::AsFd, path::Path},
    wayland_client::{QueueHandle, protocol::wl_shm_pool::WlShmPool},
};

pub struct Canvas {
    pub surface: WlSurface,
    /// What it shows and where clicks land, relative to `origin`.
    pub drawing: Drawing,
    pub origin: (i32, i32),
    /// Zero while it shows nothing.
    pub size: (i32, i32),
    /// Repaint even when the drawing matches, for reloaded files or images.
    pub dirty: bool,
    /// Active or queued uncached images that a deferred repaint is waiting on.
    pub waiting: HashSet<String>,
    /// Distinct images already counted into `needed_bytes` for the deferred drawing.
    pub counted: HashSet<String>,
    /// Running total of decoded bytes for the deferred drawing, to enforce the cache cap in O(1).
    pub needed_bytes: usize,
    /// Some missing images could not enter the bounded queue yet; retry when slots open.
    pub retry: bool,
}

impl Canvas {
    pub fn new(compositor: &WlCompositor, qh: &QueueHandle<Desk>) -> Self {
        Self {
            surface: compositor.create_surface(qh, ()),
            drawing: Drawing::default(),
            origin: (0, 0),
            size: (0, 0),
            dirty: false,
            waiting: HashSet::new(),
            counted: HashSet::new(),
            needed_bytes: 0,
            retry: false,
        }
    }

    pub fn clear_wait(&mut self) {
        self.waiting.clear();
        self.counted.clear();
        self.needed_bytes = 0;
        self.retry = false;
    }

    pub fn wait_for(
        &mut self,
        waiting: HashSet<String>,
        retry: bool,
        drawing: &Drawing,
        folder: &Path,
        painter: &Painter,
    ) {
        self.waiting = waiting;
        self.retry = retry;
        self.counted.clear();
        self.needed_bytes = 0;
        for name in drawing.image_names() {
            if let Some(size) = painter.known_image_size(folder, &name)
                && self.counted.insert(name)
            {
                self.needed_bytes = self.needed_bytes.saturating_add(size);
            }
        }
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<&str> {
        let (dx, dy) = self.origin;
        self.drawing.hit(x as f32 - dx as f32, y as f32 - dy as f32)
    }

    /// Only the clickable parts take the pointer. Shadows let it through.
    pub fn listen(&self, compositor: &WlCompositor, qh: &QueueHandle<Desk>) {
        let region = compositor.create_region(qh, ());
        for hit in &self.drawing.hits {
            region.add(
                hit.x.floor() as i32 + self.origin.0,
                hit.y.floor() as i32 + self.origin.1,
                hit.width.ceil() as i32,
                hit.height.ceil() as i32,
            );
        }
        self.surface.set_input_region(Some(&region));
        region.destroy();
    }

    /// It hides everything below, so the compositor need not draw that.
    pub fn cover(&self, compositor: &WlCompositor, size: (i32, i32), qh: &QueueHandle<Desk>) {
        let region = compositor.create_region(qh, ());
        region.add(0, 0, size.0, size.1);
        self.surface.set_opaque_region(Some(&region));
        region.destroy();
    }

    /// Copy a picture to shared memory. The compositor frees it after use.
    pub fn buffer(
        &self,
        shm: &wl_shm::WlShm,
        picture: Pixmap,
        painter: &mut Painter,
        qh: &QueueHandle<Desk>,
    ) -> std::io::Result<WlBuffer> {
        let (width, height) = (picture.width() as i32, picture.height() as i32);
        let mut pixels = picture.take();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let mut file = File::from(memfd_create("meridian-look", MemfdFlags::CLOEXEC)?);
        file.write_all(&pixels)?;
        let pool: WlShmPool = shm.create_pool(file.as_fd(), pixels.len() as i32, qh, ());
        let format = wl_shm::Format::Argb8888;
        let buffer = pool.create_buffer(0, width, height, width * 4, format, qh, ());
        pool.destroy();
        painter.reuse(pixels);
        Ok(buffer)
    }

    pub fn show(&self, buffer: &WlBuffer, size: (i32, i32)) {
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage_buffer(0, 0, size.0, size.1);
        self.surface.commit();
    }

    pub fn clear(&mut self) {
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.size = (0, 0);
        self.drawing = Drawing::default();
        self.dirty = false;
        self.clear_wait();
    }
}

//! One immutable original, a bounded edit history and two generations of
//! preview resources so a newly dispatched frame can replace the last one.
use {
    super::{
        catalogue::{Catalogue, Notes},
        files,
        film::{Recipe, Space, Stock},
        library, process,
    },
    image::{Rgb32FImage, RgbImage},
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::{Arc, atomic::AtomicBool},
    },
    tempfile::NamedTempFile,
};

pub(super) struct Project {
    pub id: String,
    pub source: Arc<Rgb32FImage>,
    pub recipe: Recipe,
    pub notes: Notes,
    pub draft: bool,
    name: String,
    preview: Rgb32FImage,
    reduced: Rgb32FImage,
    history: Vec<Recipe>,
    cursor: usize,
    original: NamedTempFile,
    rendered: Frame,
    previous: Option<Frame>,
    swatches: Vec<NamedTempFile>,
    loupe: Option<NamedTempFile>,
    pub readonly: bool,
    proposal: Option<(Recipe, Frame)>,
}

struct Frame {
    recipe: Recipe,
    size: (u32, u32),
    file: NamedTempFile,
    histogram: Vec<u32>,
    #[cfg(target_os = "macos")]
    still: Option<super::apple::Still>,
}

pub(super) fn fit(src: &Rgb32FImage, edge: u32) -> Rgb32FImage {
    let (w, h) = src.dimensions();
    let max = w.max(h);
    if max <= edge {
        return src.clone();
    }
    // imageops::thumbnail adds an integer rounding bias even for f32
    // inputs. Average in linear space without an offset.
    let (ow, oh) = ((w * edge / max).max(1), (h * edge / max).max(1));
    Rgb32FImage::from_fn(ow, oh, |x, y| {
        let (x0, x1) = (x * w / ow, (x + 1) * w / ow);
        let (y0, y1) = (y * h / oh, (y + 1) * h / oh);
        let mut sum = [0.; 3];
        for row in y0..y1 {
            let start = ((row * w + x0) * 3) as usize;
            for pixel in src.as_raw()[start..start + ((x1 - x0) * 3) as usize]
                .as_chunks::<3>()
                .0
            {
                for c in 0..3 {
                    sum[c] += pixel[c];
                }
            }
        }
        image::Rgb(sum.map(|v| v / ((x1 - x0) * (y1 - y0)) as f32))
    })
}

fn histogram(image: &RgbImage) -> Vec<u32> {
    let mut bins = [0u32; 40];
    for p in image.pixels() {
        let y = 54 * p[0] as usize + 183 * p[1] as usize + 19 * p[2] as usize;
        bins[y * 40 / 65536] += 1;
    }
    let max = bins.iter().max().copied().unwrap_or(1).max(1);
    bins.iter()
        .map(|n| (40. * (*n as f32 / max as f32).sqrt()).round() as u32)
        .collect()
}

impl Frame {
    fn make(root: &Path, src: &Rgb32FImage, recipe: Recipe) -> Result<Self, String> {
        let result = process::render(src, recipe, &AtomicBool::new(false))?;
        let rgb = process::encode(&result, Space::Srgb);
        Ok(Self {
            recipe,
            size: src.dimensions(),
            file: files::preview(root, &rgb)?,
            histogram: histogram(&rgb),
            #[cfg(target_os = "macos")]
            still: super::apple::Still::publish(&result),
        })
    }
}

impl Project {
    pub fn open(path: &Path, root: &Path, db: &Catalogue) -> Result<Self, String> {
        let stamp = library::stamp(path);
        let bytes = files::read(path)?;
        let id = files::identity(&bytes);
        let source = Arc::new(files::decode(&bytes, path)?);
        db.record(&id, path, &stamp)?;
        let stored = db.recipe(&id);
        let readonly = stored.is_err();
        let recipe = stored.unwrap_or_default().unwrap_or_default();
        let preview = fit(&source, 1100);
        let small = fit(&preview, 200);
        let swatches = [Stock::Portra, Stock::Velvia, Stock::TriX]
            .into_iter()
            .map(|stock| {
                let image = process::render(
                    &small,
                    Recipe {
                        stock,
                        ..Default::default()
                    },
                    &AtomicBool::new(false),
                )?;
                files::preview(root, &process::encode(&image, Space::Srgb))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            notes: db.notes(&id)?,
            id,
            source,
            recipe,
            readonly,
            proposal: None,
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            rendered: Frame::make(root, &preview, recipe)?,
            original: files::preview(root, &process::encode(&preview, Space::Srgb))?,
            reduced: fit(&preview, 480),
            preview,
            swatches,
            draft: false,
            history: vec![recipe],
            cursor: 0,
            previous: None,
            loupe: None,
        })
    }

    pub fn develop(
        &mut self,
        root: &Path,
        db: &mut Catalogue,
        recipe: Recipe,
        draft: bool,
        step: Option<usize>,
    ) -> Result<(), String> {
        if self.readonly {
            return Err("This edit needs a newer Film Lab.".into());
        }
        let input = if draft {
            &self.reduced
        } else {
            &self.preview
        };
        recipe.validate()?;
        // Frames never cross projects. The original is immutable, so only
        // the recipe (including output space) and viewport can vary here.
        let matches = |frame: &Frame| frame.recipe == recipe && frame.size == input.dimensions();
        let rendered = if self.previous.as_ref().is_some_and(matches) {
            self.previous.take().ok_or("Missing cached preview.")?
        } else if self
            .proposal
            .as_ref()
            .is_some_and(|(_, frame)| matches(frame))
        {
            self.proposal.take().ok_or("Missing reviewed preview.")?.1
        } else {
            Frame::make(root, input, recipe)?
        };
        if !draft && (step.is_some() || self.history[self.cursor] != recipe) {
            db.save(&self.id, recipe, false)?;
            self.notes = db.notes(&self.id)?;
            if let Some(i) = step {
                self.cursor = i;
            } else {
                self.history.truncate(self.cursor + 1);
                self.history.push(recipe);
                if self.history.len() > 100 {
                    self.history.remove(0);
                }
                self.cursor = self.history.len() - 1;
            }
        }
        self.proposal = None;
        self.previous = Some(std::mem::replace(&mut self.rendered, rendered));
        self.recipe = recipe;
        self.draft = draft;
        self.loupe = None;
        Ok(())
    }

    pub fn history(&mut self, root: &Path, db: &mut Catalogue, redo: bool) -> Result<(), String> {
        let i = if redo {
            (self.cursor + 1).min(self.history.len() - 1)
        } else {
            self.cursor.saturating_sub(1)
        };
        self.develop(root, db, self.history[i], false, Some(i))
    }

    pub fn variant(&mut self, root: &Path, db: &mut Catalogue, new: bool) -> Result<(), String> {
        if new {
            db.save(&self.id, self.recipe, false)?;
            db.save(&self.id, self.recipe, true)?;
        } else {
            db.next_variant(&self.id)?;
        }
        let recipe = db.recipe(&self.id)?.unwrap_or_default();
        if recipe != self.recipe {
            let frame = Frame::make(root, &self.preview, recipe)?;
            self.previous = Some(std::mem::replace(&mut self.rendered, frame));
        }
        self.recipe = recipe;
        self.notes = db.notes(&self.id)?;
        self.history = vec![recipe];
        self.cursor = 0;
        self.loupe = None;
        Ok(())
    }

    pub fn inspect(&mut self, root: &Path, center: [f32; 2]) -> Result<(), String> {
        let [x, y, w, h] = process::bounds(&self.source, self.recipe);
        let (tw, th) = (w.min(420), h.min(320));
        let origin = |c: f32, n: u32, t: u32| {
            ((c.clamp(0., 1.) * n as f32) as u32)
                .saturating_sub(t / 2)
                .min(n - t)
        };
        let (sx, sy) = (self.source.width() as f32, self.source.height() as f32);
        let crop = [
            (x + origin(center[0], w, tw)) as f32 / sx,
            (y + origin(center[1], h, th)) as f32 / sy,
            tw as f32 / sx,
            th as f32 / sy,
        ];
        let result = process::render(
            &self.source,
            Recipe {
                crop,
                ..self.recipe
            },
            &AtomicBool::new(false),
        )?;
        self.loupe = Some(files::preview(
            root,
            &process::encode(&result, Space::Srgb),
        )?);
        Ok(())
    }

    pub fn review(&mut self, root: &Path, text: &str) -> Result<(), String> {
        if text.len() > 4096 || self.readonly {
            return Err("Choose an editable photo and a short recipe.".into());
        }
        let patch: serde_json::Map<String, Value> =
            serde_json::from_str(text).map_err(|_| "Paste recipe changes as a JSON object.")?;
        let mut current = json!(self.recipe);
        for (key, value) in patch {
            current[key] = value;
        }
        let recipe = serde_json::from_value::<Recipe>(current)
            .map_err(|_| "Unknown or invalid recipe setting.")?
            .validate()?;
        self.proposal = Some((recipe, Frame::make(root, &self.preview, recipe)?));
        Ok(())
    }

    pub fn decide(&mut self, root: &Path, db: &mut Catalogue, accept: bool) -> Result<(), String> {
        let recipe = self.proposal.as_ref().ok_or("Review a recipe first.")?.0;
        if accept {
            self.develop(root, db, recipe, false, None)?;
        } else {
            self.proposal = None;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Value {
        #[cfg(target_os = "macos")]
        let ring = self.rendered.still.as_ref().map(|s| &s.name);
        #[cfg(not(target_os = "macos"))]
        let ring = None::<String>;
        let proposal = self.proposal.as_ref().map(|(recipe, frame)| {
            let before = json!(self.recipe);
            let after = json!(recipe);
            let mut changes = Vec::new();
            if let Some(fields) = after.as_object() {
                for (key, value) in fields {
                    if before[key] != *value {
                        changes.push(format!("{key}  {} → {value}", before[key]));
                    }
                }
            }
            let summary = if changes.is_empty() {
                "No changes".to_owned()
            } else {
                changes.join("     ·     ")
            };
            json!({"preview":frame.file.path(),"recipe":summary})
        });
        json!({"proposal":proposal,"name":self.name,"width":self.source.width(),"height":self.source.height(),
            "recipe":self.recipe,"original":self.original.path(),"preview":self.rendered.file.path(),
            "histogram":self.rendered.histogram,"notes":self.notes,"undo":self.cursor>0,"redo":self.cursor+1<self.history.len(),
            "ring":ring,"readonly":self.readonly,"loupe":self.loupe.as_ref().map(|f|f.path()),
            "swatches":self.swatches.iter().map(|file|file.path()).collect::<Vec<_>>()})
    }
}

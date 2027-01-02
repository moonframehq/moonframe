//! Versioned, validated development settings. Serialized as JSON in the catalogue.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Stock {
    #[default]
    Portra,
    TriX,
    Velvia,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Paper {
    Crystal,
    #[default]
    Endura,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Space {
    P3,
    #[default]
    Srgb,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Recipe {
    pub version: u32,
    pub profile: u32,
    pub stock: Stock,
    pub paper: Paper,
    pub space: Space,
    pub seed: u32,
    pub tungsten: bool,
    pub push: f32,
    pub diffusion: u8,
    pub halo: u8,
    pub radius: u16,
    /// Upright [left,top,width,height] in fractions of the source.
    pub crop: [f32; 4],
    pub exposure: f32,
    pub contrast: i32,
    pub grain: u8,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            version: 1,
            profile: 1,
            seed: 17,
            tungsten: false,
            push: 0.,
            diffusion: 0,
            halo: 0,
            radius: 35,
            crop: [0., 0., 1., 1.],
            paper: Paper::Endura,
            space: Space::Srgb,
            stock: Stock::Portra,
            exposure: 0.,
            contrast: 0,
            grain: 20,
        }
    }
}

impl Recipe {
    pub fn validate(self) -> Result<Self, String> {
        let [x, y, w, h] = self.crop;
        if self.version != 1 || self.profile != 1 {
            return Err("This edit needs a newer Film Lab.".into());
        }
        if self.crop.iter().any(|v| !(0.0..=1.0).contains(v))
            || w <= 0.
            || h <= 0.
            || x + w > 1.00001
            || y + h > 1.00001
            || self.diffusion > 100
            || self.halo > 100
            || !(1..=200).contains(&self.radius)
            || !(-2.0..=3.0).contains(&self.push)
            || !(-3.0..=3.0).contains(&self.exposure)
            || !(-50..=50).contains(&self.contrast)
            || self.grain > 100
        {
            return Err("Adjustment outside the supported range.".into());
        }
        Ok(self)
    }
}

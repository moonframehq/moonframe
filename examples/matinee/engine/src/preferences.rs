//! Playback defaults. Track indices and sync adjustments belong to a
//! single open file, only languages, size, speed and autoplay persist.
use serde_json::{Value, json};

pub struct Preferences {
    pub speed: f64,
    pub scale: f64,
    pub autoplay: bool,
    pub audio: String,
    pub subtitles: String,
    pub delay: f64,
    pub audio_delay: f64,
}

impl Preferences {
    pub fn load() -> Self {
        let value = std::fs::read_to_string(crate::resume::folder().join("playback.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null);
        let mut prefs = Self {
            speed: 1.,
            scale: 1.,
            autoplay: true,
            audio: String::new(),
            subtitles: String::new(),
            delay: 0.,
            audio_delay: 0.,
        };
        prefs.update(&value);
        prefs
    }

    pub fn update(&mut self, value: &Value) {
        for (key, field, min, max) in [
            ("speed", &mut self.speed, 0.5, 3.),
            ("scale", &mut self.scale, 0.5, 2.),
            ("delay", &mut self.delay, -10., 10.),
            ("audio_delay", &mut self.audio_delay, -0.5, 0.5),
        ] {
            if let Some(n) = value[key].as_f64() {
                *field = n.clamp(min, max);
            }
        }
        for (key, field) in [
            ("audio", &mut self.audio),
            ("subtitles", &mut self.subtitles),
        ] {
            if let Some(lang) = value[key].as_str().filter(|s| s.len() <= 16) {
                *field = lang.to_lowercase();
            }
        }
        if let Some(on) = value["autoplay"].as_bool() {
            self.autoplay = on;
        }
    }

    pub fn value(&self) -> Value {
        json!({
            "speed": self.speed,
            "scale": self.scale,
            "autoplay": self.autoplay,
            "audio": self.audio,
            "subtitles": self.subtitles,
            "delay": self.delay,
            "audio_delay": self.audio_delay,
        })
    }

    pub fn save(&self) {
        let mut value = self.value();
        value["delay"] = json!(0.);
        value["audio_delay"] = json!(0.);
        crate::resume::save(
            &crate::resume::folder().join("playback.json"),
            &value.to_string(),
        );
    }
}

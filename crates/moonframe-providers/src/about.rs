//! The `about` native provider: what a bug report says of the app and the
//! computer it runs on.
//!
//! `app.about` is `{ app, moonframe, system? }`: two versions, and the system,
//! its processor and its memory in one line. It names no user, computer,
//! account or path. A thread reads it once, as asking the system may take a
//! while, and ends.

use {
    crate::{Handle, Native},
    moonframe_core::Data,
    serde_json::{Value, json},
};

/// Makes the provider, for the app's registry: `app` is the app's version and
/// `moonframe` that of the library it is built on.
pub fn native(app: &str, moonframe: &'static str) -> Box<dyn Native> {
    Box::new(About {
        app: app.to_owned(),
        moonframe,
    })
}

struct About {
    app: String,
    moonframe: &'static str,
}

impl Native for About {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let (app, moonframe, host) = (self.app.clone(), self.moonframe, host.clone());
        std::thread::Builder::new()
            .name("about".to_owned())
            .spawn(move || host.publish_json(&published(&app, moonframe, system())))
            .map(drop)
            .map_err(|error| format!("the system cannot be read: {error}"))
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, _host: &Handle, _from: &str, _message: Data) {}
}

fn published(app: &str, moonframe: &str, system: Option<String>) -> Value {
    let mut about = json!({ "app": app, "moonframe": moonframe });
    if let Some(system) = system {
        about["system"] = system.into();
    }
    about
}

#[cfg(feature = "system")]
fn system() -> Option<String> {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
    let read = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing())
            .with_memory(MemoryRefreshKind::nothing().with_ram()),
    );
    let (processor, memory) = read.map_or_else(
        |_| (String::new(), 0),
        |read| {
            let brand = read.cpus().first().map(|cpu| cpu.brand().to_owned());
            (brand.unwrap_or_default(), read.total_memory())
        },
    );
    let system = System::long_os_version().unwrap_or_else(|_| std::env::consts::OS.to_owned());
    Some(line(&system, &processor, std::env::consts::ARCH, memory))
}

#[cfg(not(feature = "system"))]
fn system() -> Option<String> {
    None
}

/// The system, its processor (or while that has no name, its architecture) and
/// its memory, in one line.
#[cfg(any(feature = "system", test))]
fn line(system: &str, processor: &str, architecture: &str, memory: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts = vec![words(system)];
    let processor = words(processor);
    parts.push(if processor.is_empty() {
        architecture.to_owned()
    } else {
        processor
    });
    let memory = (memory as f64 / GIB).round();
    if memory >= 1.0 {
        parts.push(format!("{memory} GB RAM"));
    }
    parts.join(", ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{Event, Events},
        std::{
            sync::{Arc, mpsc},
            time::Duration,
        },
    };

    #[test]
    fn a_line_says_what_is_known() {
        let gib = 1 << 30;
        assert_eq!(
            line("macOS 26.2 Tahoe", "Apple M1 Pro", "aarch64", 32 * gib),
            "macOS 26.2 Tahoe, Apple M1 Pro, 32 GB RAM"
        );
        // Firmware pads names, and keeps some memory for itself.
        assert_eq!(
            line(
                "Linux (Ubuntu 24.04)",
                "Some  CPU 8-Core ",
                "x86_64",
                31 * gib + gib / 2
            ),
            "Linux (Ubuntu 24.04), Some CPU 8-Core, 32 GB RAM"
        );
        assert_eq!(line("Linux", " ", "aarch64", 0), "Linux, aarch64");
    }

    #[test]
    fn it_publishes_what_published_json_shows() {
        let example: Value =
            serde_json::from_str(include_str!("../../../app/providers/about/published.json"))
                .unwrap();
        let ours = published(
            "1.11.0",
            "1.11.0",
            example["system"].as_str().map(str::to_owned),
        );
        assert_eq!(ours, example);
        assert!(published("1", "2", None).get("system").is_none());
    }

    #[test]
    fn it_is_read_once_away_from_the_caller() {
        let (told, heard) = mpsc::channel();
        let events: Events = Arc::new(move |event| drop(told.send(event)));
        let host = Handle::new("about", std::path::Path::new("."), Data::Nil, events);
        let mut about = native("1.2.3", "4.5.6");
        about.start(&host).unwrap();
        let Event::Published { data, .. } = heard.recv_timeout(Duration::from_secs(30)).unwrap()
        else {
            panic!("it published nothing");
        };
        assert_eq!(data.get("app"), Some(&Data::from("1.2.3")));
        assert_eq!(data.get("moonframe"), Some(&Data::from("4.5.6")));
        assert_eq!(data.get("system").is_some(), cfg!(feature = "system"));
        assert!(!about.needs_tick());
    }
}

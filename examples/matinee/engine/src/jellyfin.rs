//! Playing from a Jellyfin server: the stream's address (direct play, as
//! the engine decodes everything), and the reports that keep the server's
//! resume points and watched marks right. The library signed in and kept
//! the server (`servers.json` in the state folder) and its token (the
//! keychain); the engine reads both, so no token passes through the app.

use {
    serde_json::{Value, json},
    std::{
        process::Command,
        thread,
        time::{Duration, Instant},
    },
};

const SERVICE: &str = "moonframe-matinee";
/// Jellyfin counts time in ticks of 100 ns.
const TICKS: f64 = 10_000_000.;
/// How often progress goes to the server while playing.
const EVERY: Duration = Duration::from_secs(10);

/// A server item playing, and what was last told about it.
pub struct Session {
    address: String,
    token: String,
    device: String,
    item: String,
    reported: Option<Instant>,
    paused: bool,
}

/// The address, user and device kept for `server`, and its token.
fn signed_in(server: &str) -> Result<(String, String, String, String), String> {
    let text = std::fs::read_to_string(crate::resume::folder().join("servers.json"))
        .map_err(|_| "no Jellyfin server signed in".to_owned())?;
    let kept: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let entry = kept["servers"]
        .as_array()
        .and_then(|servers| servers.iter().find(|entry| entry["id"] == server))
        .ok_or("that server is not signed in")?;
    let address = entry["address"]
        .as_str()
        .ok_or("that server has no address")?
        .trim_end_matches('/')
        .to_owned();
    let user = entry["user_id"].as_str().unwrap_or_default().to_owned();
    let device = kept["device"].as_str().unwrap_or("matinee").to_owned();
    let token = token(server).ok_or("sign in to the server again")?;
    Ok((address, user, device, token))
}

/// The episode of `series` to watch next, as a `play` for it: what a
/// show's page opens ahead.
pub fn next_episode(server: &str, series: &str) -> Result<Option<Value>, String> {
    let (address, user, device, token) = signed_in(server)?;
    let answer: Value = ureq::get(&format!("{address}/Shows/NextUp"))
        .query("seriesId", series)
        .query("userId", &user)
        .query("limit", "1")
        .query("fields", "UserData")
        .header("Authorization", &authorization(&device, &token))
        .call()
        .map_err(|error| error.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))?;
    Ok(answer["Items"].get(0).map(|item| {
        let ticks = item["UserData"]["PlaybackPositionTicks"]
            .as_f64()
            .unwrap_or(0.);
        json!({
            "server": server,
            "item": item["Id"],
            "start": ticks / TICKS,
            "title": item["SeriesName"],
        })
    }))
}

/// The header Jellyfin signs a request in with: the token goes there, not
/// in the address (shown) nor in `X-Emby-Token` (refused by newer servers).
fn authorization(device: &str, token: &str) -> String {
    format!(
        "MediaBrowser Client=\"Matinee\", Device=\"Mac\", DeviceId=\"{device}\", Version=\"0.1\", Token=\"{token}\""
    )
}

fn token(server: &str) -> Option<String> {
    let found = Command::new("security")
        .args(["find-generic-password", "-s", SERVICE, "-a", server, "-w"])
        .output()
        .ok()?;
    let token = String::from_utf8(found.stdout).ok()?.trim().to_owned();
    (found.status.success() && !token.is_empty()).then_some(token)
}

impl Session {
    /// For `item` on the server `server` (its id): the stream's address,
    /// the header that carries the token (never the address, which is
    /// shown), and the session that reports on it.
    pub fn open(server: &str, item: &str) -> Result<(String, String, Self), String> {
        let (address, _, device, token) = signed_in(server)?;
        let url = format!("{address}/Videos/{item}/stream?static=true");
        let headers = format!("Authorization: {}\r\n", authorization(&device, &token));
        Ok((url, headers, Self {
            address,
            token,
            device,
            item: item.to_owned(),
            reported: None,
            paused: false,
        }))
    }

    fn post(&self, path: &str, body: Value) {
        let url = format!("{}{path}", self.address);
        let authorization = authorization(&self.device, &self.token);
        // Off the engine's loop: a slow server must not hold up playing.
        thread::spawn(move || {
            let sent = ureq::post(&url)
                .header("Authorization", &authorization)
                .header("Content-Type", "application/json")
                .send(body.to_string());
            if let Err(error) = sent {
                eprintln!("jellyfin report: {error}");
            }
        });
    }

    fn body(&self, position: f64, paused: bool) -> Value {
        json!({
            "ItemId": self.item,
            "PositionTicks": (position * TICKS) as i64,
            "IsPaused": paused,
            "CanSeek": true,
            "PlayMethod": "DirectPlay",
        })
    }

    /// Says where playback is: that it started, then every ten seconds and
    /// whenever it pauses or resumes.
    pub fn progress(&mut self, position: f64, paused: bool) {
        let path = match self.reported {
            // Opened ahead and not played yet: the server hears nothing.
            None if paused => return,
            None => "/Sessions/Playing",
            Some(at) if at.elapsed() >= EVERY || paused != self.paused => {
                "/Sessions/Playing/Progress"
            },
            Some(_) => return,
        };
        self.post(path, self.body(position, paused));
        self.reported = Some(Instant::now());
        self.paused = paused;
    }

    /// Says it stopped at `position`: the server keeps it as the resume
    /// point, or marks the item watched near its end.
    pub fn stopped(&self, position: f64) {
        if self.reported.is_some() {
            self.post("/Sessions/Playing/Stopped", self.body(position, false));
        }
    }
}

/// Optional playback metadata, looked up off the command loop. The
/// episode list starts with the playing item, including across seasons.
pub fn extras(play: &Value) -> (Option<Value>, Value) {
    let Some(server) = play["server"].as_str() else {
        return (None, Value::Null);
    };
    let Some(item) = play["item"].as_str() else {
        return (None, Value::Null);
    };
    let Ok((address, user, device, token)) = signed_in(server) else {
        return (None, Value::Null);
    };
    let get = |path: &str| -> Option<Value> {
        let body = ureq::get(&format!("{address}{path}"))
            .header("Authorization", &authorization(&device, &token))
            .config()
            .timeout_global(Some(Duration::from_secs(8)))
            .build()
            .call()
            .ok()?
            .body_mut()
            .read_to_string()
            .ok()?;
        serde_json::from_str(&body).ok()
    };
    let next = play["series"].as_str().and_then(|series| {
        let response = get(&format!(
            "/Shows/{series}/Episodes?userId={user}&startItemId={item}&limit=2"
        ))?;
        following(&response, server, series, item)
    });
    let markers = get(&format!("/MediaSegments/{item}")).unwrap_or_default();
    let segments = markers["Items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(segment)
        .collect();
    (next, Value::Array(segments))
}

fn segment(marker: &Value) -> Option<Value> {
    let kind = marker["Type"].as_str()?;
    if !matches!(kind, "Intro" | "Recap" | "Outro" | "Preview" | "Commercial") {
        return None;
    }
    let start = marker["StartTicks"].as_f64()? / TICKS;
    let end = marker["EndTicks"].as_f64()? / TICKS;
    (start >= 0. && end > start).then(|| json!({"kind": kind, "start": start, "end": end}))
}

fn following(response: &Value, server: &str, series: &str, item: &str) -> Option<Value> {
    let list = response["Items"].as_array()?;
    let episode = list.get(list.iter().position(|e| e["Id"] == item)? + 1)?;
    let id = episode["Id"].as_str()?;
    if id == item {
        return None;
    }
    Some(json!({"server":server,"item":id,"series":series,
        "title":episode["Name"].as_str().unwrap_or("Next episode"),
        "start":episode["UserData"]["PlaybackPositionTicks"].as_f64().unwrap_or_default()/TICKS}))
}

#[cfg(test)]
mod tests {
    use crate::jellyfin::{following, json};
    #[test]
    fn skip_requires_a_known_segment_with_an_end() {
        let mut marker = json!({"Type":"Intro","StartTicks":5000000,"EndTicks":20000000});
        assert_eq!(crate::jellyfin::segment(&marker).unwrap()["start"], 0.5);
        marker["EndTicks"] = json!(0);
        assert!(crate::jellyfin::segment(&marker).is_none());
    }

    #[test]
    fn follows_the_playing_episode_only() {
        let episodes = json!({"Items":[{"Id":"a"},{"Id":"b","Name":"Second","UserData":{"PlaybackPositionTicks":20000000}}]});
        let next = following(&episodes, "server", "show", "a").unwrap();
        assert_eq!(next["item"], "b");
        assert_eq!(next["start"], 2.);
        assert!(following(&episodes, "server", "show", "b").is_none());
        assert!(following(&episodes, "server", "show", "c").is_none());
    }
}

//! The forecast for the places the user picked, from Open-Meteo, which asks
//! for no account. `types.luau` beside this crate says what it publishes and
//! hears.
//!
//! Requests are `send`s, so a slow answer holds nothing up: each comes back
//! to `receive` with its tag, `search:<n>` or `place:<id>:<n>`. The places are
//! kept in `storage` with their last forecast, shown until the next.
use {
    moonframe_provider::{Provider, host_call},
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

/// Places at once: one request each, and the host takes eight.
const MAX_PLACES: usize = 6;
/// The longest search, in characters.
const MAX_SEARCH: usize = 80;
/// Where the places are kept.
const KEPT: &str = "places";

#[derive(Default)]
pub struct Weather {
    places: Vec<Value>,
    found: Option<Vec<Value>>,
    /// Counts searches: an answer to an earlier one is dropped.
    search: u64,
    searching: bool,
    /// Counts forecasts asked for, and the last one of each place: an answer
    /// to an earlier one is dropped.
    asks: u64,
    asked: BTreeMap<u64, u64>,
    error: Option<String>,
}

impl Provider for Weather {
    fn start(_: Value) -> Result<Self, String> {
        let kept: Value = host_call("storage", "get", &json!({ "key": KEPT }))?;
        Ok(Self {
            places: kept["value"].as_array().cloned().unwrap_or_default(),
            ..Self::default()
        })
    }

    fn tick(&mut self) -> Option<Value> {
        self.refresh();
        Some(self.published())
    }

    fn receive(&mut self, message: Value) -> Option<Value> {
        if let Some(answer) = message.get("http") {
            self.answered(answer);
        } else if let Some(words) = message["search"].as_str() {
            self.look_for(words);
        } else if let Some(id) = message["add"].as_u64() {
            self.add(id);
        } else if let Some(id) = message["remove"].as_u64() {
            self.places.retain(|place| place["id"] != id);
            self.asked.remove(&id);
            self.keep();
        } else if message["refresh"] == true {
            self.refresh();
        } else {
            return None;
        }
        Some(self.published())
    }
}

impl Weather {
    fn published(&self) -> Value {
        let places: Vec<Value> = self.places.iter().map(shown).collect();
        let mut out = json!({ "places": places, "searching": self.searching });
        if let Some(found) = &self.found {
            let found: Vec<Value> = found.iter().map(shown).collect();
            out["found"] = json!(found);
        }
        if let Some(error) = &self.error {
            out["error"] = json!(error);
        }
        out
    }

    fn look_for(&mut self, words: &str) {
        let words: String = words.trim().chars().take(MAX_SEARCH).collect();
        self.search += 1;
        self.error = None;
        self.found = None;
        self.searching = !words.is_empty();
        if words.is_empty() {
            return;
        }
        let url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?count=6&format=json&name={}",
            encoded(&words)
        );
        if let Err(error) = send(&url, &format!("search:{}", self.search)) {
            self.searching = false;
            self.error = Some(error);
        }
    }

    fn add(&mut self, id: u64) {
        let picked = self
            .found
            .iter()
            .flatten()
            .find(|place| place["id"] == id)
            .cloned();
        let Some(place) = picked else {
            return;
        };
        self.found = None;
        self.error = None;
        if self.places.iter().any(|kept| kept["id"] == id) {
            return;
        }
        if self.places.len() >= MAX_PLACES {
            self.error = Some(format!("{MAX_PLACES} places at most: remove one first."));
            return;
        }
        self.places.push(place);
        self.keep();
        self.ask(self.places.len() - 1);
    }

    fn refresh(&mut self) {
        (0..self.places.len()).for_each(|index| self.ask(index));
    }

    /// Asks for a place's forecast. Its answer comes to `receive`.
    fn ask(&mut self, index: usize) {
        let place = &mut self.places[index];
        let (Some(id), Some(url)) = (place["id"].as_u64(), forecast_url(place)) else {
            return;
        };
        self.asks += 1;
        match send(&url, &format!("place:{id}:{}", self.asks)) {
            Ok(()) => {
                self.asked.insert(id, self.asks);
            },
            Err(error) => place["error"] = json!(error),
        }
    }

    fn answered(&mut self, answer: &Value) {
        let tag = answer["tag"].as_str().unwrap_or("");
        let body = body(answer);
        if let Some(search) = tag.strip_prefix("search:") {
            if search != self.search.to_string() {
                return;
            }
            self.searching = false;
            match body {
                Ok(body) => self.found = Some(places(&body)),
                Err(error) => self.error = Some(error),
            }
        } else if let Some((id, ask)) = tag
            .strip_prefix("place:")
            .and_then(|tag| tag.split_once(':'))
            .and_then(|(id, ask)| Some((id.parse::<u64>().ok()?, ask.parse::<u64>().ok()?)))
        {
            if self.asked.get(&id) != Some(&ask) {
                return;
            }
            let place = self.places.iter_mut().find(|place| place["id"] == id);
            let Some(place) = place else {
                return;
            };
            match body.and_then(|body| forecast(&body)) {
                Ok((now, days)) => {
                    place["now"] = now;
                    place["days"] = days;
                    place["error"] = Value::Null;
                    self.keep();
                },
                Err(error) => place["error"] = json!(error),
            }
        }
    }

    fn keep(&self) {
        let kept: Result<Value, String> = host_call(
            "storage",
            "set",
            &json!({ "key": KEPT, "value": self.places }),
        );
        if let Err(error) = kept {
            moonframe_provider::log(&format!("the places are not kept: {error}"));
        }
    }
}

fn forecast_url(place: &Value) -> Option<String> {
    let (lat, lon) = (place["lat"].as_f64()?, place["lon"].as_f64()?);
    Some(format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&timezone=auto\
         &forecast_days=7&current=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"
    ))
}

fn send(url: &str, tag: &str) -> Result<(), String> {
    let sent: Result<Value, String> = host_call("http", "send", &json!({ "url": url, "tag": tag }));
    sent.map(drop)
}

/// An answer's JSON, or why there is none, in words for the user.
fn body(answer: &Value) -> Result<Value, String> {
    if answer.get("error").is_some_and(|error| !error.is_null()) {
        return Err("Open-Meteo could not be reached.".to_owned());
    }
    match answer["status"].as_u64() {
        Some(200) => answer["body"]
            .as_str()
            .and_then(|body| serde_json::from_str(body).ok())
            .ok_or_else(|| "Open-Meteo's answer could not be read.".to_owned()),
        Some(429) => Err("Open-Meteo is busy. Try again later.".to_owned()),
        status => Err(format!("Open-Meteo answered {}.", status.unwrap_or(0))),
    }
}

/// The places of a search's answer: none has no `results`.
fn places(body: &Value) -> Vec<Value> {
    let results = body["results"].as_array().into_iter().flatten();
    results
        .filter(|place| place["id"].is_u64() && place["name"].is_string())
        .map(|place| {
            let region: Vec<&str> = [&place["admin1"], &place["country"]]
                .into_iter()
                .filter_map(Value::as_str)
                .filter(|part| !part.is_empty())
                .collect();
            json!({
                "id": place["id"], "name": place["name"], "region": region.join(", "),
                "lat": place["latitude"], "lon": place["longitude"], "days": [],
            })
        })
        .collect()
}

/// What it is like now, and each day to come.
fn forecast(body: &Value) -> Result<(Value, Value), String> {
    let (current, daily) = (&body["current"], &body["daily"]);
    let (Some(code), Some(celsius)) = (
        current["weather_code"].as_u64(),
        current["temperature_2m"].as_f64(),
    ) else {
        return Err("Open-Meteo has no forecast there.".to_owned());
    };
    let now = json!({ "code": code, "celsius": celsius, "day": current["is_day"] != 0 });
    let dates = daily["time"].as_array().into_iter().flatten();
    let days: Vec<Value> = dates
        .enumerate()
        // The last day may not be known yet.
        .filter(|(at, _)| {
            daily["weather_code"][at].is_u64()
                && daily["temperature_2m_max"][at].is_number()
                && daily["temperature_2m_min"][at].is_number()
        })
        .map(|(at, date)| {
            json!({
                "date": date, "code": daily["weather_code"][at],
                "high": daily["temperature_2m_max"][at], "low": daily["temperature_2m_min"][at],
                "rain": daily["precipitation_probability_max"][at],
            })
        })
        .collect();
    Ok((now, json!(days)))
}

/// A place as mods see it: without where it is on the map.
fn shown(place: &Value) -> Value {
    let mut out = place.clone();
    if let Some(fields) = out.as_object_mut() {
        fields.retain(|key, value| key != "lat" && key != "lon" && !value.is_null());
    }
    out
}

/// Text for a query, everything but the plainest characters escaped.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

moonframe_provider::export!(Weather);

#[cfg(test)]
mod tests;

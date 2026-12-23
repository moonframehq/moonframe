use super::*;

fn found() -> Value {
    json!({ "results": [
        { "id": 2267057, "name": "Lisbon", "latitude": 38.71, "longitude": -9.13,
          "admin1": "Lisbon District", "country": "Portugal" },
        { "name": "no id" },
    ] })
}

fn answer(tag: &str, body: &Value) -> Value {
    json!({ "tag": tag, "status": 200, "body": body.to_string() })
}

fn read() -> Value {
    json!({
        "current": { "temperature_2m": 16.4, "weather_code": 2, "is_day": 1 },
        "daily": {
            "time": ["2026-12-22", "2026-12-23"], "weather_code": [2, null],
            "temperature_2m_max": [17.2, null], "temperature_2m_min": [10.1, null],
            "precipitation_probability_max": [5, null],
        },
    })
}

#[test]
fn a_search_lists_places_without_their_coordinates() {
    let mut weather = Weather {
        search: 1,
        searching: true,
        ..Weather::default()
    };
    weather.answered(&answer("search:1", &found()));
    let out = weather.published();
    assert_eq!(
        out["found"],
        json!([{ "id": 2267057, "name": "Lisbon", "region": "Lisbon District, Portugal", "days": [] }])
    );
    assert_eq!(out["searching"], false);
}

#[test]
fn an_answer_to_an_earlier_search_is_dropped() {
    let mut weather = Weather {
        search: 2,
        searching: true,
        ..Weather::default()
    };
    weather.answered(&answer("search:1", &found()));
    assert!(weather.published().get("found").is_none());
    assert_eq!(weather.published()["searching"], true);
}

#[test]
fn a_forecast_leaves_out_days_not_known_yet() {
    let (now, days) = forecast(&read()).unwrap();
    assert_eq!(now, json!({ "code": 2, "celsius": 16.4, "day": true }));
    assert_eq!(
        days,
        json!([{ "date": "2026-12-22", "code": 2, "high": 17.2, "low": 10.1, "rain": 5 }])
    );
}

#[test]
fn a_failed_read_keeps_the_forecast_before_it() {
    let mut place = places(&found()).remove(0);
    let (now, days) = forecast(&read()).unwrap();
    place["now"] = now;
    place["days"] = days;
    let mut weather = Weather {
        places: vec![place],
        ..Weather::default()
    };
    weather.answered(&json!({ "tag": "place:2267057", "error": "timed out" }));
    let shown = &weather.published()["places"][0];
    assert_eq!(shown["error"], "Open-Meteo could not be reached.");
    assert_eq!(shown["days"][0]["high"], 17.2);
}

#[test]
fn a_search_is_escaped() {
    assert_eq!(encoded("São Paulo&x=1"), "S%C3%A3o%20Paulo%26x%3D1");
}

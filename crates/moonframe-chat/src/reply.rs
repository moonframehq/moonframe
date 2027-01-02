//! Private provider replies, either to a component or its originating window.
use {moonframe_providers::Handle, serde_json::Value};

pub(crate) fn send(host: &Handle, to: &str, answer: &Value) {
    if let Ok(data) = moonframe_providers::from_json(answer) {
        host.send(to, data);
    }
}

pub(crate) fn send_to(
    host: &Handle,
    origin: moonframe_providers::Origin,
    to: &str,
    answer: &Value,
) {
    if let Ok(data) = moonframe_providers::from_json(answer) {
        host.send_to_origin(origin, to, data);
    }
}

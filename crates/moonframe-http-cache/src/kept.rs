//! An answer as it is kept: a line of JSON with its status and headers, then
//! its body as it came.

use {
    moonframe_http::{HeaderMap, HeaderName, Response, header},
    serde::{Deserialize, Serialize},
};

/// Of what is kept: another version's is not read.
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct Head {
    version: u32,
    status: u16,
    headers: Vec<(String, String)>,
}

pub(crate) fn write(response: &Response) -> serde_json::Result<Vec<u8>> {
    let headers = response
        .headers
        .iter()
        // A session is not part of an answer.
        .filter(|(name, _)| *name != header::SET_COOKIE)
        .filter_map(|(name, value)| {
            Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
        })
        .collect();
    let mut bytes = serde_json::to_vec(&Head {
        version: VERSION,
        status: response.status,
        headers,
    })?;
    bytes.push(b'\n');
    bytes.extend_from_slice(&response.body);
    Ok(bytes)
}

/// `None` for what [`write`] did not make whole.
pub(crate) fn read(bytes: &[u8]) -> Option<Response> {
    // JSON written on one line has no line's end in it.
    let end = bytes.iter().position(|byte| *byte == b'\n')?;
    let head: Head = serde_json::from_slice(bytes.get(..end)?).ok()?;
    if head.version != VERSION {
        return None;
    }
    let mut headers = HeaderMap::new();
    for (name, value) in head.headers {
        headers.append(name.parse::<HeaderName>().ok()?, value.parse().ok()?);
    }
    Some(Response {
        status: head.status,
        headers,
        body: bytes.get(end + 1..)?.to_vec(),
    })
}

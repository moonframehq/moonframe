// keep-sorted start
mod config;
mod process;
// keep-sorted end

use std::{
    fmt,
    io::{self, Write},
    marker::PhantomData,
};

use {
    moonkit_exec::{SYSTEM_EXEC_COMMAND, SystemExecReply, SystemExecRequest},
    serde::{
        Deserialize, Deserializer, Serialize,
        de::{MapAccess, Visitor, value::MapAccessDeserializer},
    },
};

use crate::worker::config::Config;

const LINE_LIMIT: usize = 1_048_576;

// Serde also accepts positional arrays for structs. Require named fields
// without losing duplicate-field checks by first parsing into a JSON Value.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Named<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        d.deserialize_map(Named(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dispatch {
    op: String,
    request: Object<SystemExecRequest>,
}

pub(crate) fn serve() -> io::Result<()> {
    let config = Config::load()?;
    send(&serde_json::json!({
        "version": 1,
        "id": config.id,
        "operations": [SYSTEM_EXEC_COMMAND],
    }))?;

    send(&dispatch(&config).unwrap_or_else(error))
}

fn dispatch(config: &Config) -> Result<SystemExecReply, &'static str> {
    let Object(Dispatch {
        op,
        request: Object(request),
    }) = receive()?;
    if op != SYSTEM_EXEC_COMMAND {
        return Err("unsupported operation");
    }
    let (command, timeout) = config.authorize(&request)?;
    process::execute(command, timeout).map_err(|e| {
        eprintln!("worker execution failed: {e}");
        "worker execution failed"
    })
}

fn error(reason: &str) -> SystemExecReply {
    SystemExecReply::Error {
        error: reason.to_owned(),
    }
}

fn receive() -> Result<Object<Dispatch>, &'static str> {
    // No buffered reader may consume bytes behind the cancellation monitor.
    let mut line = Vec::new();
    let mut buf = [0; 8192];
    while line.len() < LINE_LIMIT {
        let n = rustix::io::read(io::stdin(), &mut buf).map_err(|_| "request read failed")?;
        if n == 0 {
            return Err("incomplete request");
        }
        let chunk = &buf[..n];
        if line.len() + n > LINE_LIMIT {
            break;
        }
        line.extend_from_slice(chunk);
        if let Some(end) = chunk.iter().position(|&b| b == b'\n') {
            if end + 1 != n {
                return Err("expected one request");
            }
            return serde_json::from_slice(&line).map_err(|_| "invalid request");
        }
    }
    Err("request too large")
}

fn send(value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    if line.len() >= LINE_LIMIT {
        return Err(io::Error::other("reply too large"));
    }
    line.push(b'\n');
    let mut out = io::stdout().lock();
    out.write_all(&line)?;
    out.flush()
}

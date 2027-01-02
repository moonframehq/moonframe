use {
    crate::{IO_TIMEOUT, LIMIT, config::Target},
    moonkit_exec::{SYSTEM_EXEC_COMMAND, SystemExecReply, SystemExecRequest},
    serde::{Deserialize, Serialize},
    std::{fmt, process::Stdio, time::Duration},
    tokio::{
        io::{self, AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        process::Command,
        time::timeout,
    },
};

pub(crate) const MAX_MS: u64 = 300_000;
const REPLY_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(crate) enum Failure {
    Refused(&'static str),
    Unknown(&'static str),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => write!(f, "not dispatched: {reason}"),
            Self::Unknown(reason) => write!(
                f,
                "outcome unknown: {reason}. Do not retry. Check the worker first."
            ),
        }
    }
}

pub(crate) struct Request {
    line: Vec<u8>,
    budget: Duration,
}

impl Request {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Failure> {
        #[derive(Serialize)]
        struct Envelope {
            op: &'static str,
            request: SystemExecRequest,
        }

        if !is_object(bytes) {
            return Err(Failure::Refused("expected a request object"));
        }
        let request: SystemExecRequest = serde_json::from_slice(bytes)
            .map_err(|_| Failure::Refused("invalid system.exec.v1 request"))?;
        request
            .validate()
            .map_err(|_| Failure::Refused("invalid strings or forbidden environment key"))?;
        if request.program.contains(['/', '\\']) || matches!(request.program.as_str(), "." | "..") {
            return Err(Failure::Refused("program must be an operation name"));
        }
        if let Some(cwd) = &request.cwd
            && (cwd.is_empty()
                || cwd.starts_with('/')
                || cwd.contains(['\\', ':'])
                || cwd.split('/').any(|s| s == ".."))
        {
            return Err(Failure::Refused(
                "cwd must be relative within the worker root",
            ));
        }
        if !(1..=MAX_MS).contains(&request.timeout_ms) {
            return Err(Failure::Refused("timeoutMs must be 1 through 300000"));
        }
        let budget = Duration::from_millis(request.timeout_ms) + REPLY_GRACE;
        let mut line = serde_json::to_vec(&Envelope {
            op: SYSTEM_EXEC_COMMAND,
            request,
        })
        .map_err(|_| Failure::Refused("cannot encode request"))?;
        line.push(b'\n');
        if line.len() as u64 > LIMIT {
            return Err(Failure::Refused("worker request too large"));
        }
        Ok(Self { line, budget })
    }
}

fn is_object(bytes: &[u8]) -> bool {
    bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
}

pub(crate) async fn line(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader.take(LIMIT).read_until(b'\n', &mut bytes).await?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if !bytes.ends_with(b"\n") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(bytes))
}

fn handshake(id: &str, bytes: &[u8]) -> Result<(), Failure> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Hello {
        version: u32,
        id: String,
        operations: Vec<String>,
    }
    let hello: Hello =
        serde_json::from_slice(bytes).map_err(|_| Failure::Refused("invalid worker hello"))?;
    if !is_object(bytes)
        || hello.version != 1
        || hello.id != id
        || hello.operations != [SYSTEM_EXEC_COMMAND]
    {
        return Err(Failure::Refused("worker identity or protocol mismatch"));
    }
    Ok(())
}

async fn reply(output: &mut (impl AsyncBufRead + Unpin)) -> Result<SystemExecReply, Failure> {
    let bytes = line(output)
        .await
        .ok()
        .flatten()
        .filter(|b| is_object(b))
        .ok_or(Failure::Unknown("lost or invalid reply"))?;
    serde_json::from_slice(&bytes).map_err(|_| Failure::Unknown("invalid worker reply"))
}

pub(crate) async fn execute(
    target: &Target,
    request: Request,
    cancel: impl Future<Output = ()>,
) -> Result<SystemExecReply, Failure> {
    let mut child = Command::from(target.command())
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Failure::Refused("cannot start worker transport"))?;
    let mut input = child
        .stdin
        .take()
        .ok_or(Failure::Refused("no worker stdin"))?;
    let mut output = BufReader::new(
        child
            .stdout
            .take()
            .ok_or(Failure::Refused("no worker stdout"))?,
    );

    tokio::pin!(cancel);
    let result = async {
        let hello = tokio::select! {
            biased;
            _ = &mut cancel => return Err(Failure::Refused("cancelled")),
            hello = timeout(IO_TIMEOUT, line(&mut output)) => hello
                .map_err(|_| Failure::Refused("worker hello deadline"))?
                .ok().flatten().ok_or(Failure::Refused("missing or oversized worker hello"))?,
        };
        handshake(target.id(), &hello)?;

        // Even a failed write may have delivered the command. Keep stdin alive
        // until the complete reply arrives, since EOF is the worker's cancel.
        let exchange = async {
            timeout(IO_TIMEOUT, input.write_all(&request.line))
                .await
                .map_err(|_| Failure::Unknown("write deadline"))?
                .map_err(|_| Failure::Unknown("write failed"))?;
            reply(&mut output).await
        };
        tokio::select! {
            biased;
            _ = &mut cancel => Err(Failure::Unknown("cancelled")),
            result = timeout(request.budget, exchange) => result.map_err(|_| Failure::Unknown("reply deadline"))?,
        }
    }.await;

    drop(input);
    drop(output);
    // Give the worker (or ssh channel) time to act on EOF and reap its children.
    if !matches!(
        timeout(Duration::from_secs(2), child.wait()).await,
        Ok(Ok(_))
    ) {
        let _ = timeout(Duration::from_secs(1), child.kill()).await;
    }
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            LIMIT,
            worker::{Failure, Request, handshake, line, reply},
        },
        moonkit_exec::SystemExecReply,
        serde_json::{Value, json},
    };

    #[test]
    fn exact_handshake() {
        let hello = json!({"version":1,"id":"box","operations":["system.exec.v1"]});
        assert!(handshake("box", hello.to_string().as_bytes()).is_ok());
        for (key, v) in [
            ("version", json!(2)),
            ("id", json!("Box")),
            ("operations", json!(["other"])),
            ("extra", json!(1)),
        ] {
            let mut bad = hello.clone();
            bad[key] = v;
            assert!(handshake("box", bad.to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn literal_arguments_and_frame_limit() {
        let mut request = json!({"program":"test","args":["","$HOME","; echo hi","a\nb"],"timeoutMs":300000,"cwd":"src","env":{"LANG":"C"}});
        let encoded = Request::parse(request.to_string().as_bytes()).unwrap();
        assert!(encoded.line.ends_with(b"\n"));
        assert_eq!(
            serde_json::from_slice::<Value>(&encoded.line).unwrap(),
            json!({"op":"system.exec.v1","request":request})
        );
        request["args"] = json!(["x".repeat(LIMIT as usize)]);
        assert!(Request::parse(request.to_string().as_bytes()).is_err());
    }

    #[tokio::test]
    async fn only_complete_strict_replies_are_delivered() {
        for malformed in [
            "",
            "{}\n",
            "{\"error\":\"partial\"}",
            "[\"bad\"]\n",
            "{\"error\":\"bad\",\"extra\":true}\n",
            "{\"stdout\":\"ok\",\"stderr\":\"\",\"exitCode\":0,\"error\":\"ambiguous\"}\n",
        ] {
            assert!(matches!(
                reply(&mut malformed.as_bytes()).await,
                Err(Failure::Unknown(_))
            ));
        }
        for delivered in [
            SystemExecReply::Error {
                error: "refused".into(),
            },
            SystemExecReply::Completed {
                stdout: "a\nb".into(),
                stderr: "err".into(),
                exit_code: 12,
            },
        ] {
            let wire = format!("{}\n", serde_json::to_string(&delivered).unwrap());
            assert_eq!(reply(&mut wire.as_bytes()).await.unwrap(), delivered);
        }
    }

    #[tokio::test]
    async fn newline_counts_and_partial_eof_is_not_a_frame() {
        let mut bytes = vec![b'x'; LIMIT as usize];
        assert!(line(&mut bytes.as_slice()).await.is_err());
        bytes.pop();
        assert!(line(&mut bytes.as_slice()).await.is_err());
        bytes.push(b'\n');
        assert_eq!(line(&mut bytes.as_slice()).await.unwrap(), Some(bytes));
    }
}

// keep-sorted start
mod config;
mod mcp;
mod worker;
// keep-sorted end

use {
    crate::{
        config::Target,
        worker::{Failure, Request},
    },
    std::{env, process::ExitCode, time::Duration},
    tokio::{
        io::{self, AsyncReadExt, AsyncWriteExt},
        runtime::Builder,
        time::timeout,
    },
};

const LIMIT: u64 = 1 << 20;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const USAGE: &str = "usage: simple-worker-host (run|mcp) --target ID";

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        },
    }
}

fn start() -> Result<(), (u8, String)> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [mode, flag, id] = args.as_slice() else {
        return Err((2, USAGE.into()));
    };
    let Some(id) = id.to_str().filter(|id| config::valid_id(id)) else {
        return Err((2, "invalid target ID".into()));
    };
    if flag != "--target" || (mode != "run" && mode != "mcp") {
        return Err((2, USAGE.into()));
    }
    let refused = |reason| (2, format!("{id}: {}", Failure::Refused(reason)));
    let target = Target::load(id).map_err(refused)?;
    let runtime = Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| refused("runtime unavailable"))?;
    let result = if mode == "run" {
        runtime.block_on(run(&target)).map_err(|failure| {
            let code = if matches!(failure, Failure::Unknown(_)) {
                3
            } else {
                2
            };
            (code, format!("{id}: {failure}"))
        })
    } else {
        runtime.block_on(mcp::serve(target)).map_err(|_| {
            (
                3,
                format!("{id}: MCP transport failed. In-flight outcome unknown. Do not retry."),
            )
        })
    };
    // Tokio's blocking stdin read cannot be interrupted on a broken stdout.
    runtime.shutdown_background();
    result
}

async fn output(mut bytes: Vec<u8>) -> io::Result<()> {
    bytes.push(b'\n');
    if bytes.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    timeout(IO_TIMEOUT, async {
        let mut out = io::stdout();
        out.write_all(&bytes).await?;
        out.flush().await
    })
    .await?
}

async fn run(target: &Target) -> Result<(), Failure> {
    let mut bytes = Vec::new();
    timeout(
        IO_TIMEOUT,
        io::stdin().take(LIMIT + 1).read_to_end(&mut bytes),
    )
    .await
    .map_err(|_| Failure::Refused("stdin deadline"))?
    .map_err(|_| Failure::Refused("stdin unavailable"))?;
    if bytes.len() as u64 > LIMIT {
        return Err(Failure::Refused("input too large"));
    }
    let request = Request::parse(&bytes)?;
    let reply = worker::execute(target, request, std::future::pending()).await?;
    output(serde_json::to_vec(&reply).map_err(|_| Failure::Unknown("cannot encode reply"))?)
        .await
        .map_err(|_| Failure::Unknown("cannot deliver reply"))
}

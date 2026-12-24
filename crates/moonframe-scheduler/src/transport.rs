use {
    super::*,
    protocol::{Catalog, Session},
    std::{
        cell::RefCell,
        fs::{self, OpenOptions},
        io::{self, BufRead, Write},
        os::unix::fs::{DirBuilderExt, PermissionsExt},
        rc::Rc,
        time::Duration,
    },
    tokio::{
        io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::{UnixListener, UnixStream},
        sync::watch,
    },
};

const LIMIT: usize = 1 << 20;
const HELP:&str="moonframe-schedulerd init DIR          create private state, print operator token once
moonframe-schedulerd serve DIR         run one scheduler in the foreground
moonframe-schedulerd launchd DIR       print a macOS LaunchAgent plist without installing it
moonframe-schedulerd admin DIR SCOPE OP [JSON]  trusted operator (grant, revoke, reviews, review, approve, decline, publish, snapshot, withdraw, inbox, holds, release_hold)
moonframe-schedulerd mcp DIR           stdio MCP bridge
admin and mcp read MOONFRAME_SCHEDULER_TOKEN from the environment";

pub(super) fn run(args: Vec<String>) -> Result<()> {
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h" | "help") {
        println!("{HELP}");
        return Ok(());
    }
    let dir = Path::new(args.get(1).context(HELP)?);
    let path = dir.join("scheduler.sqlite");
    if args[0] == "init" {
        fs::DirBuilder::new().mode(0o700).create(dir)?;
        let db = store::open(&path)?;
        let token = format!("{}{}", id(), id());
        db.execute("INSERT INTO grants VALUES(?,'','admin','')", [digest(
            &token,
        )])?;
        println!("{token}");
        return Ok(());
    }
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.permissions().mode() & 0o077 == 0 && path.is_file(),
        "need a private initialized directory"
    );
    if args[0] == "launchd" {
        let exe = std::env::current_exe()?;
        let state = dir.canonicalize()?;
        let program = xml_path(&exe)?;
        let root = xml_path(&state)?;
        ensure!(
            state.as_os_str().len() + 2 < 104,
            "use a shorter state path for the Unix socket"
        );
        println!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>Label</key><string>org.moonframe.scheduler</string>
  <key>ProgramArguments</key>
  <array><string>{program}</string><string>serve</string><string>{root}</string></array>
  <key>KeepAlive</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>ThrottleInterval</key><integer>10</integer>
</dict>
</plist>"#
        );
        return Ok(());
    }
    let socket = dir.join("s");
    if args[0] == "serve" {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))?;
        lock.try_lock().context("scheduler already running")?;
        if socket.exists() {
            fs::remove_file(&socket)?;
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return tokio::task::LocalSet::new().block_on(&runtime, serve(&path, &socket));
    }
    // A chat passes only its public identifier through ACP's visible
    // --mcp-server arguments. The operator and receiver never use this path.
    let token = if args[0] == "mcp" && args.get(2).is_some_and(|s| s == "--chat") {
        let chat = args.get(3).context(HELP)?;
        ensure!(
            !chat.is_empty() && chat.bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            "invalid chat"
        );
        fs::read_to_string(dir.join(format!("agent-{chat}")))?
    } else {
        std::env::var("MOONFRAME_SCHEDULER_TOKEN").context("missing scheduler credential")?
    };
    ensure!(
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid credential"
    );
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    let channel = match args[0].as_str() {
        "mcp" => "mcp",
        "admin" => "admin",
        _ => bail!(HELP),
    };
    writeln!(stream, "{channel} {token}")?;
    match args[0].as_str() {
        "admin" => {
            let body = if let Some(value) = args.get(4) {
                if value == "-" {
                    serde_json::from_reader(io::stdin())?
                } else {
                    serde_json::from_str(value)?
                }
            } else {
                json!({})
            };
            let request = json!({"scope":args.get(2).context(HELP)?,"operation":args.get(3).context(HELP)?,"args":body});
            writeln!(stream, "{request}")?;
            let mut line = String::new();
            io::BufReader::new(stream).read_line(&mut line)?;
            ensure!(!line.is_empty(), "operator request rejected");
            let reply: V = serde_json::from_str(&line)?;
            println!("{reply}");
            ensure!(reply["ok"] == true, "operator request failed");
        },
        "mcp" => {
            let mut writer = stream.try_clone()?;
            std::thread::spawn(move || {
                let _ = io::copy(&mut io::stdin().lock(), &mut writer);
                let _ = writer.shutdown(std::net::Shutdown::Write);
            });
            io::copy(&mut stream, &mut io::stdout().lock())?;
        },
        _ => bail!(HELP),
    }
    Ok(())
}

fn xml_path(path: &Path) -> Result<String> {
    let s = path.to_str().context("launchd paths must be UTF-8")?;
    ensure!(!s.chars().any(char::is_control), "invalid launchd path");
    Ok(s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
}

struct Service {
    db: RefCell<Connection>,
    catalog: Catalog,
    changes: watch::Sender<u64>,
}
impl Service {
    fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    fn advance(&self) -> Result<Option<i64>> {
        let mut db = self.db.borrow_mut();
        let before = db.total_changes();
        let next = store::advance(&mut db, Utc::now().timestamp())?;
        if db.total_changes() != before {
            self.changed()
        }
        Ok(next)
    }
}

async fn serve(path: &Path, socket: &Path) -> Result<()> {
    let svc = Rc::new(Service {
        db: RefCell::new(store::open(path)?),
        catalog: Catalog::load()?,
        changes: watch::channel(0).0,
    });
    let listener = UnixListener::bind(socket)?;
    let mut changes = svc.changes.subscribe();
    let capacity = std::sync::Arc::new(tokio::sync::Semaphore::new(128));
    loop {
        let next = svc.advance()?;
        changes.borrow_and_update();
        let wait = async {
            if let Some(t) = next {
                tokio::time::sleep(Duration::from_millis(
                    (t * 1000 - Utc::now().timestamp_millis()).max(0) as u64,
                ))
                .await;
            } else {
                std::future::pending::<()>().await
            }
        };
        tokio::select! {
            _=wait=>{},
            _=changes.changed()=>{},
            accepted=listener.accept()=>{
                let (stream,_)=accepted?;
                if let Ok(permit)=capacity.clone().try_acquire_owned(){
                    let s=svc.clone();
                    tokio::task::spawn_local(async move{
                        let _permit=permit;
                        let _=session(stream,s).await;
                    });
                }
            },
        }
    }
}

// Keep the partial frame across select! cancellation when an event arrives.
async fn frame<R: AsyncBufRead + Unpin>(r: &mut R, buf: &mut Vec<u8>) -> Result<bool> {
    loop {
        let data = r.fill_buf().await?;
        if data.is_empty() {
            return Ok(false);
        }
        let lf = data.iter().position(|b| *b == b'\n');
        let n = lf.unwrap_or(data.len());
        ensure!(buf.len() + n < LIMIT, "frame too large");
        buf.extend_from_slice(&data[..n]);
        r.consume(n + usize::from(lf.is_some()));
        if lf.is_some() {
            return Ok(true);
        }
    }
}

async fn session(stream: UnixStream, svc: Rc<Service>) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut input = BufReader::new(reader);
    let mut buf = vec![];
    let received =
        tokio::time::timeout(Duration::from_secs(5), frame(&mut input, &mut buf)).await??;
    ensure!(received, "denied");
    let (channel, token) = std::str::from_utf8(&buf)?
        .split_once(' ')
        .context("denied")?;
    ensure!(token.len() == 64, "denied");
    let mut session = Session::connect(&svc.db.borrow(), token, channel)?;
    buf.clear();
    let mut changes = svc.changes.subscribe();
    loop {
        let messages = tokio::select! {
            received=frame(&mut input,&mut buf)=>{
                if !received?{break}
                let parsed=wire::parse(&buf);
                buf.clear();
                if let Ok(v)=parsed{
                    svc.advance()?;
                    let mut db=svc.db.borrow_mut();
                    let before=db.total_changes();
                    let reply=session.request(&mut db,&svc.catalog,v,Utc::now().timestamp())?;
                    if db.total_changes()!=before{svc.changed()}
                    reply.into_iter().collect::<Vec<_>>()
                }else{vec![protocol::error(&V::Null,-32700,"Parse error")]}
            },
            _=changes.changed()=>session.hints(&svc.db.borrow())?,
        };
        for message in messages {
            let line = format!("{message}\n");
            ensure!(line.len() <= LIMIT, "response exceeds limit");
            tokio::time::timeout(Duration::from_secs(10), writer.write_all(line.as_bytes()))
                .await??;
        }
    }
    Ok(())
}

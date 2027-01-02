//! Pull from durable receiver_pending on startup and on invalidation. Leave
//! busy chats unclaimed. Only one authorized dispatch may reach the writer.
use {
    super::*,
    crate::{Phase, wake::ASLEEP},
    chrono::{DateTime, Utc},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
    turn::{Outcome, Signal},
};

impl Worker {
    pub(super) fn pin_path(&self, d: &V) -> Result<PathBuf> {
        Ok(self.home.dir.join(format!(
            "pin-{}-{}",
            string(d, "job_id")?,
            d["revision"].as_u64().context("Missing revision")?
        )))
    }

    pub(super) fn target(&self, binding: &str) -> Result<String> {
        fs::read_to_string(self.home.dir.join(format!("chat-{binding}")))
            .context("Unknown conversation")
    }

    pub(super) fn pump(&self) -> Result<()> {
        let mut rpc = self.home.rpc(McpRole::Receiver)?;
        let host = self.home.register(&mut rpc)?;
        let deliveries = rpc.items("receiver_pending", json!({"receiver_id":host}))?;
        let mut seen = HashSet::new();
        let mut outcome = Ok(());
        for delivery in &deliveries {
            // Only the oldest delivery for each binding can advance.
            let binding = string(delivery, "binding_id")?;
            if !seen.insert(binding) {
                continue;
            }

            let result = match delivery["state"].as_str() {
                Some("pending") => self.deliver(&mut rpc, &host, delivery),
                // After authorization only receipts may be replayed.
                Some("authorized" | "started") => {
                    let id = string(delivery, "delivery_id")?;
                    flush(&self.home, &mut rpc, id)
                },
                _ => continue,
            };
            if let Err(error) = result {
                outcome = Err(error);
            }
        }
        outcome
    }

    pub(super) fn ready(&self, d: &V) -> Result<Option<V>> {
        let chat = self.target(string(d, "binding_id")?)?;
        let pin = read(&self.pin_path(d)?).context("Missing local approval")?;
        ensure!(pin["chat"] == chat, "Conversation changed");
        let mut state = lock(&self.shared);
        let c = state
            .chat(&chat)
            .filter(|c| c.owner == "shell" && !c.closing && !state.detached)
            .context("Conversation unavailable")?;
        if pin["kind"] != "wake_conversation" {
            return Ok(Some(pin));
        }
        if matches!(&c.phase,Phase::Ended(why) if why==ASLEEP) {
            ensure!(
                c.session.as_deref() == pin["session"].as_str()
                    && pin["agent"] == c.agent
                    && pin["cwd"] == c.cwd,
                "Sleeping conversation changed"
            );
            state.scheduler.resume.insert(chat.clone());
            state.scheduler.waiting.insert(chat);
            self.host.wake();
            return Ok(None);
        }
        if turn::busy(&state, &chat) {
            state.scheduler.waiting.insert(chat);
            return Ok(None);
        }
        turn::identity(&state, &chat, Some(&pin))?;
        Ok(Some(pin))
    }

    fn deliver(&self, rpc: &mut Rpc, host: &str, d: &V) -> Result<()> {
        let ready = self.ready(d);
        if matches!(ready, Ok(None)) {
            return Ok(());
        }
        let id = string(d, "delivery_id")?;
        let key = json!({"receiver_id":host,"delivery_id":id});
        let mut lease = key.clone();
        lease["request_id"] = json!(request());
        let claim = rpc.call("receiver_claim", lease.clone())?;
        lease["lease_id"] = claim["lease_id"].clone();
        lease["request_id"] = json!(request());
        let pin = match ready {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(()),
            Err(e) => {
                lease["state"] = json!("blocked");
                lease["reason"] = json!(e.to_string());
                rpc.call("receiver_receipt", lease)?;
                return Ok(());
            },
        };
        let custody = self.home.dir.join(format!("lease-{id}"));
        save(&custody, &lease.to_string())?;
        rpc.call("receiver_accept", lease.clone())?;
        lease["request_id"] = json!(request());
        lease["binding_id"] = d["binding_id"].clone();
        lease["if_revision"] = d["revision"].clone();
        let auth = rpc.call("receiver_authorize", lease)?;
        let _ = fs::remove_file(custody);
        let mut receipt = key;
        receipt["dispatch_id"] = auth["dispatch_id"].clone();
        let job_id = string(d, "job_id")?;
        let action = self.execute(&pin, &auth, id, job_id, receipt.clone());
        match action {
            Ok(None) => return Ok(()),
            Ok(Some(publication)) => {
                receipt["state"] = json!("completed");
                receipt["publication_id"] = json!(publication);
            },
            Err(e) => {
                receipt["state"] = json!("failed");
                receipt["reason"] = json!(e.to_string().chars().take(512).collect::<String>());
            },
        }
        receipt["request_id"] = json!(request());
        record(&self.home, &receipt)?;
        flush(&self.home, rpc, id)
    }

    pub(super) fn execute(
        &self,
        pin: &V,
        auth: &V,
        id: &str,
        job_id: &str,
        receipt: V,
    ) -> Result<Option<String>> {
        let chat = string(pin, "chat")?;
        let d = &auth["delivery"];
        ensure!(pin["kind"] == d["kind"], "Incorrect delivery type");
        let end = DateTime::parse_from_rfc3339(string(auth, "start_by")?)?;
        ensure!(Utc::now() < end, "Authorization expired");
        if d["kind"] == "chat" {
            let file = self.home.dir.join("messages");
            let mut items = if file.exists() {
                read(&file)?
            } else {
                json!([])
            };
            let list = items.as_array_mut().context("Invalid local messages")?;
            list.insert(
                0,
                json!({
                    "chat": chat,
                    "time": Utc::now().to_rfc3339(),
                    "delivery_id": id,
                    "job_id": job_id,
                    "result": auth["result"],
                }),
            );
            list.truncate(20);
            save(&file, &items.to_string())?;
            return Ok(Some(id.to_owned()));
        }
        let instruction = string(d, "instruction")?;
        let text = prompt(id, instruction, &auth["result"]);
        let deadline = Instant::now()
            + Duration::from_secs(
                d["limits"]["wall_seconds"]
                    .as_u64()
                    .context("No turn limit")?,
            );
        let rx = {
            let mut state = lock(&self.shared);
            ensure!(Utc::now() < end, "Authorization expired");
            turn::dispatch(&mut state, chat, pin, text, deadline)?
        };
        // After enqueue, failure to track must be ambiguous, never a retry.
        let home = self.home.clone();
        if let Err(e) = thread::Builder::new()
            .name("scheduled-turn".into())
            .spawn(move || {
                if let Err(e) = track(home, receipt, rx, deadline) {
                    tracing::warn!("scheduler: turn receipt unavailable: {e}")
                }
            })
        {
            tracing::warn!("scheduler: lost receipt tracker: {e}")
        }
        Ok(None)
    }
}

/// What the chat is sent. The result stays JSON on one line, whatever a source
/// put in it, so it can't pass for a line of the approved instruction.
pub(super) fn prompt(id: &str, instruction: &str, result: &V) -> String {
    let instruction = format!("{instruction}\n\n{}", events::several(result));
    moonframe_chat_view::scheduled::prompt(id, instruction.trim_end(), result)
}

// Keep start and terminal evidence independently until acknowledged.
// Duplicate flushes use the same idempotency keys across reconnects.
fn record(home: &Home, receipt: &V) -> Result<()> {
    let id = string(receipt, "delivery_id")?;
    let kind = if receipt["state"] == "started" {
        "start"
    } else {
        "end"
    };
    save(
        &home.dir.join(format!("receipt-{id}-{kind}")),
        &receipt.to_string(),
    )
}

fn flush(home: &Home, rpc: &mut Rpc, id: &str) -> Result<()> {
    for kind in ["start", "end"] {
        let path = home.dir.join(format!("receipt-{id}-{kind}"));
        let receipt = match read(&path) {
            Ok(v) => v,
            Err(_) if !path.exists() => continue,
            Err(e) => return Err(e),
        };
        rpc.call("receiver_receipt", receipt)?;
        let _ = fs::remove_file(path);
    }
    Ok(())
}

fn track(home: Home, mut receipt: V, rx: mpsc::Receiver<Signal>, deadline: Instant) -> Result<()> {
    loop {
        let signal = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Signal::End(
                Outcome::Unknown,
                "Lost turn evidence or exceeded time limit",
            ));
        receipt["request_id"] = json!(request());
        match signal {
            Signal::Started(turn) => {
                receipt["state"] = json!("started");
                receipt["turn_id"] = json!(turn);
            },
            Signal::End(state, reason) => {
                receipt["state"] = json!(state);
                if !reason.is_empty() {
                    receipt["reason"] = json!(reason);
                }
                record(&home, &receipt)?;
                return flush(
                    &home,
                    &mut home.rpc(McpRole::Receiver)?,
                    string(&receipt, "delivery_id")?,
                );
            },
        }
        record(&home, &receipt)?;
        if let Err(e) = home
            .rpc(McpRole::Receiver)
            .and_then(|mut rpc| flush(&home, &mut rpc, string(&receipt, "delivery_id")?))
        {
            tracing::warn!("scheduler: start receipt saved for replay: {e}");
        }
    }
}

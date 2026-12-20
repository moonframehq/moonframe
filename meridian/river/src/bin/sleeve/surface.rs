use super::Result;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::SyncSender,
    },
    thread,
};

pub enum Event {
    // keep-sorted start
    Exit(u64),
    Input(u64, String),
    Supervisor(String),
    // keep-sorted end
}

pub struct Surface {
    id: u64,
    child: Child,
    last: Value,
}

impl Surface {
    pub fn spawn(root: &Path, role: &str, sender: SyncSender<Event>) -> Result<Self> {
        let mut command = Command::new("/usr/bin/python3");
        command
            .arg("-I")
            .arg(root.join("sleeve.py"))
            .arg(role)
            .env("GDK_BACKEND", "wayland")
            .env("WAYLAND_DEBUG", "client");
        Self::launch(command, role, sender)
    }

    pub(super) fn launch(
        mut command: Command,
        role: &str,
        sender: SyncSender<Event>,
    ) -> Result<Self> {
        // Pipe notifications can outlive a reaped child and even PID reuse.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        println!("surface {role} pid={pid}");
        let reader = BufReader::new(child.stdout.take().ok_or("no pipe")?);
        thread::spawn(move || {
            for line in reader.lines().map_while(std::result::Result::ok) {
                if sender.send(Event::Input(id, line)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Event::Exit(id));
        });
        Ok(Self {
            id,
            child,
            last: Value::Null,
        })
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn draw(&mut self, view: Value) -> Result<()> {
        if self.last != view {
            writeln!(
                self.child.stdin.as_mut().ok_or("missing adapter")?,
                "{view}"
            )?;
            self.last = view;
        }
        Ok(())
    }
    pub fn kill(&mut self) -> Result<()> {
        self.child.kill()?;
        Ok(())
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

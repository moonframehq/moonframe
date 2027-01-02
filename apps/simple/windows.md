# Simple on Windows x64

Windows support is experimental. Public Windows downloads stay disabled
until the native package and desktop experience have been verified.

Keep the whole extracted folder together and launch `Simple.exe`. It finds
`sheprd-acp.exe` beside it. Each chat uses a private named pipe owned by the
signed-in Windows user. Closing and reopening Simple reconnects to a running
chat. Closing the chat ends its helper and agent.

You need a local agent. If none is found, **Install** uses the system
`npm.cmd` with pinned global packages and lifecycle scripts disabled.
Alternatively, copy a command into PowerShell and select **Look again**.
Restart Simple after installing Node.js or changing PATH. [Goose](goose.md)
has its own PowerShell installer and needs `goose configure`.

The pinned Windows helper lacks Lumen. The Unix scheduler, workflow service
and agent SSH key are unavailable here.

## Build and check

From Git Bash on an x64 Windows build machine with Moonframe's build
dependencies, Python 3.11+, Visual Studio C++ redistributable files and
Inno Setup, run the following in the repository root.

```bash
cargo build --locked --release -p moonframe-app
cargo test --locked -p moonframe-chat --test peer
APPS=simple scripts/release/package-apps.sh target/simple-check target/release/moonframe.exe
```

For a nonstandard Visual Studio installation, set `VCToolsRedistDir` to the
redistributable directory containing `x64/Microsoft.VC*.CRT`. Packaging
verifies the Sheprd ZIP digest, stages the helper and its runtime DLLs,
and tests agent discovery, an offline ACP reply and reconnection before
creating the ZIP and installer. It also checks that Simple loads its own
app. Before publishing, test both packages on a clean Windows desktop
with a real agent, including reopening a chat and editing its window.

# Usage

Your AI plans' usage in the status line: Claude, Codex, Copilot, Cursor, Gemini,
OpenRouter and about ninety more. For the starter app and [Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe mod link examples/plugins/usage
moonframe --profile simple mod link examples/plugins/usage
```

- A click opens a sheet with each service's limits, when they reset, whether
  you are spending faster than they allow, and any balance.
- In a narrow window the services furthest from their limits say less, then
  leave the line, so nothing overlaps. In the **Detailed** look, a right-click
  picks the most they say: **Automatic** (what fits), **Medium** (one limit),
  **Small** (a bar and a percentage) or **Tiny** (the percentage).
- Its page in Settings, behind the gear beside it in Plugins, picks the look:
  **Detailed** (a bar and two limits per service), **Tightest** (one meter for
  the service nearest its limit), **Pills** (a percentage per service, colored
  as it nears its limit) or **Quiet** (a dot while all is fine, words only near
  a limit).

The numbers come from the app's `usage` provider (`app.usage`), which reads
each agent's own sign-in on this computer and asks its service at most every
10 minutes, sleeping in between. Its settings, such as services to hide or
another machine to read over SSH, are in `app/providers/usage/provider.toml`.

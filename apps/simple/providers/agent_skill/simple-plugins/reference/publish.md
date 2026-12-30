# Publishing a plugin

1. Find the linked plugin with `simple mod list`. Use its `local/name` if
   the name alone is ambiguous. Ask where to publish if the user did not
   specify a GitHub owner and repository. Use the plugin's name for the
   repository when possible. A single `main.luau` mod takes the repo's name
   when installed.
2. Check the plugin and run its tests. Give it a README explaining what
   it does, what it accesses and how to install it. Review its source for
   secrets, local paths, private examples, personal data and credentials.
   A file list alone cannot catch these. Keep private data outside the
   plugin or exclude it in the plugin's own `.gitignore`.
   For a [Wasm provider](wasm.md), build and test a fresh `provider.wasm`
   beside `provider.toml` so users need no Rust. Keep its crate in `source/`
   if publishing both. Check that the preview includes the component.
   A source-only release requires Rust with `wasm32-wasip2` on every
   computer. The preview never runs Cargo.
   For a `ui.web_view` page, keep its runtime bundle in `web/`. Check that
   the preview includes its `index.html`, scripts, styles, licenses and assets.
   Keep private files and build inputs outside the published folders.
3. Preview with `simple mod publish local/next-train owner/next-train`.
   This works with a plain folder. For an existing empty public repository
   or an update to a plugin published this way, append `--existing`.
   That checks GitHub and shows the changes. Git and a signed-in GitHub
   CLI (`gh`) are needed to publish.
4. Show the user the exact public destination, file list, any deletions
   and what you found in review. Ask for approval before publishing.
   Once approved, repeat the preview command with `--public CODE`, using
   the code printed by that preview. If it no longer matches, preview
   again and review what changed. Never change a private repo's visibility
   or force a push. The linked folder stays editable, with its history private.
5. Share the resulting commit link and install command. Anyone can use
   **Plugins… → Add from Git…** with `github.com/owner/next-train`, or run
   `simple mod install github.com/owner/next-train`. Append `@COMMIT` to pin it.

## Optional review

To request a listing, clone <https://github.com/moonframehq/moonframe> to
`~/code/moonframe`. Worktrees and Project Editor also discover repositories
directly under `~/dev`, `~/src`, `~/Projects` and `~/work`. Add the plugin to
`website/site/plugins.json` using the public commit returned by the publish
command. Run `python3 website/tools/plugins.py --fetch` and open a pull request.

```json
{
  "repository": "owner/next-train",
  "commit": "0123456789abcdef0123456789abcdef01234567",
  "apps": ["simple"],
  "title": "Next Train",
  "description": "The next departures from your stop, in the line under the chat",
  "access": "Web requests to api.example.com"
}
```

`access` names everything it reaches outside the app's window. Omit it if
there is nothing to declare. `simple mod icon <folder>` prints a `miniature`
to use as its icon in the list.

A plugin that uses only `status`, `status-right` and `right` can run in Moonframe's
starter app too: `"apps": ["moonframe", "simple"]`. To contribute a bundled
plugin under `examples/plugins/<name>` or develop Simple itself in that clone,
read [simple-dev.md](simple-dev.md). The whole guide is
<https://github.com/moonframehq/moonframe/blob/main/docs/plugins.md>.

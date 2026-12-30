# Publishing a plugin

1. Put it in a public git repository, with a README that says what it does and
   all it reaches. Source only: no builds, no binaries but images. Ask the user
   before you create the repository or push.
2. Anyone can then add it: **Plugins… → Add from Git…** and `owner/repo`, or
   `simple mod install owner/repo`. End it with `@` and a tag or a commit for that
   version.
3. To have it in the list of reviewed plugins, clone
   <https://github.com/moonframehq/moonframe> to `~/code/moonframe` (or directly
   under `~/code`, `~/dev`, `~/src`, `~/Projects`, or `~/work` so Simple's
   Worktrees and Project Editor discover it automatically), add an entry to
   `website/site/plugins.json`, check it with
   `python3 website/tools/plugins.py --fetch`, and open a pull request:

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

   `access` names everything it reaches outside the app's window; leave it out
   if that is nothing. `simple mod icon <folder>` prints a `miniature` to add, its
   icon in the list.

A plugin that uses only `status`, `status-right` and `right` can run in Moonframe's
starter app too: `"apps": ["moonframe", "simple"]`. To contribute a bundled
plugin under `examples/plugins/<name>` or develop Simple itself in that clone,
read [simple-dev.md](simple-dev.md). The whole guide is
<https://github.com/moonframehq/moonframe/blob/main/docs/plugins.md>.

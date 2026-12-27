# Feedback dashboard

A trial for [the plan for unattended automations](../../plans/unattended-automations.md):
what people say about Pi Roam, as a Simple window. Not part of any app.

```sh
python3 collect.py fetch DIR    # new posts to DIR/posts.json; prints those to label
# a model with no tools labels them, as they are untrusted text; save its answer
# as DIR/labels.json: { "<id>": "built|bug|good|critical|other" }
python3 collect.py window DIR   # DIR/main.luau, the window
```

Copy `main.luau` to a `window-<number>` folder in Simple's `mods` to use it.
Reddit refuses both its search feed and its JSON to scripts, so it is not a
source. Posts stay in `DIR`: don't commit them.

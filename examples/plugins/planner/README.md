# Planner

Planner brings [Daybook](../../daybook) into Simple. It ships turned off.
Turn on **Planner** in Plugins or approve Simple’s request to enable
`bundled/planner`. The activity opens immediately. Use the calendar icon
in the activity bar to return to it.

## Planning a day

- **Agenda** opens on today. Use the day strip or arrows to browse. Press
  Enter in the quick entry field to add a task for that day. Today also
  shows unfinished overdue tasks.
- **Inbox** holds undated tasks and events. Capture a task here and click
  **Today** to schedule it, or open it and pick another date.
- **Calendar** starts in Month. Click a day to open its agenda or an item
  to edit it. Drag an item to another day. In **3 days** and **Week**,
  dropping a timed item also sets its start time in half-hour steps.
- **Task** and **Event** open the full editor. Set a date, optional 24-hour
  time and duration in minutes. Choose **Inbox** to clear the schedule.
  Repeating items advance one day, week or month from the scheduled date
  each time you check them off. A monthly item due on January 31 moves to
  February’s last day and then March 31. Only the next occurrence is stored.
  Choose **Never** to stop repeating.
- **Notes** searches titles and bodies. Create a note from the agenda to
  attach it to that day, or from Notes to start without a date.
- **Habits** tracks daily check-ins separately from scheduled tasks. Press
  Enter to add a daily habit or use **Habit** to set a numeric goal.
  Use the step buttons for partial progress. Click a day in the last week
  to correct a check-in. Progress resets at local midnight.

Click an item to edit it. **Save** applies the draft and **Cancel** discards
it. Deletion requires a second click. Drafts are temporary. There is no
calendar account sync, agent access to records or background reminder service.

## Storage and access

The native `planner` provider writes the profile’s `planner.json` by
temporary file and rename. For Simple this is normally
`$XDG_DATA_HOME/moonframe/simple/planner.json`, defaulting to
`~/.local/share/moonframe/simple/planner.json`. Daybook has its own profile.
If a write fails, keep Simple open and use **Retry save** after fixing
the filesystem problem. Back up the file with Simple closed. Avoid editing
it from a second process while the planner is running.

The [provider manifest](providers/planner/provider.toml) enables on-demand
startup and restricts both `readers` and `writers` to the guarded
`planner#shown` instance. The icon does not request data. The full activity
sends `{ watch = true }` to `provider:planner` and gets private
`{ planner = snapshot, unsaved = boolean }` messages in the requesting
window. Public `app.planner` contains only availability. The activity
disables saved mod state. With neither list configured, standalone Daybook
keeps its original shared snapshot and message API.

The provider sends the planner in one snapshot, subject to Moonframe’s
10,000-value message limit. Each field and list entry counts toward that
limit. A very large planner can outgrow it. The activity reports the error
and the JSON file remains on disk. Titles are limited to 200 characters
and bodies to 20,000.

Use a build with the updated native `planner` feature. Run these checks
from the repository root.

```sh
just types examples/plugins/planner
cargo test --locked -p moonframe-planner --lib
cargo test --locked -p moonframe-core --lib simple_planner::
cargo test --locked --release -p moonframe-core --lib simple_planner::activity_cost -- --ignored --nocapture
```

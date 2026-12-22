# Plugins

A plugin adds something to one Moonframe app: a sidebar, a status bar item, a
whole panel. It is a package, as `moonframe mod new` makes, in a public GitHub
repository. **Plugins…** in the app menu lists the reviewed ones made for the
app you are in.

## Using them

- **Available** lists what you can install. Each entry says what the plugin
  reaches and links to its repository.
- **Installed** turns a plugin on or off, or removes it. A package the app
  itself needs is shown there and cannot be removed.
- **Add from Git…** installs any other plugin: type `owner/repo` for GitHub,
  or the address of any git repository, `https://` or SSH. End it with `@` and
  a branch, tag or commit to pick a version. Nobody has reviewed these, so the
  app always asks first.
- The app changes as soon as a plugin does; nothing restarts.

A reviewed plugin that only draws in the app's window installs at once. One that runs a
program, builds a provider, uses a capability such as web requests, or takes
the place of a mod the app trusts asks first, listing each of those. The
question comes from the files being installed, not from the list.

`moonframe mod install owner/repo` does the same from a terminal, and
`moonframe mod update` fetches the latest of a plugin added without a commit.
An app built sealed has no Plugins… item.

## Getting yours listed

1. Make it with `moonframe mod new`, try it in the app with `moonframe
   --profile <app> mod link <folder>`, and push it to GitHub.
2. Add an entry to
   [`website/site/plugins.json`](../website/site/plugins.json):

   ```json
   {
     "repository": "owner/repo",
     "commit": "0123456789abcdef0123456789abcdef01234567",
     "apps": ["moonframe"],
     "title": "Clock",
     "description": "The time in the status bar",
     "access": "Runs a small shell script as you"
   }
   ```

   | Field | Holds |
   |---|---|
   | `repository` | its GitHub repository |
   | `commit` | the full hash of the commit to review: what everyone installs |
   | `apps` | the apps it is for, by the `name` in their `moonframe.toml`; `moonframe` is the starter |
   | `title` | up to 40 characters |
   | `description` | what it does, up to 160 characters |
   | `access` | what it reaches outside the app's window, up to 160 characters; leave it out if nothing |

3. Check it: `python3 website/tools/plugins.py --fetch`. To see your entry in
   the app, start it with `MOONFRAME_PLUGINS=/path/to/plugins.json`.
4. Open a pull request.

To publish a new version, send another pull request with its commit. People
who have the plugin keep the version they installed; to move to the new one,
they remove it and install it again.

## What a review looks at

- The code at that commit does what the description says.
- `access` names everything it runs or reaches, in words a user understands.
- It works in each app under `apps`.

A review reads the code once. It is not a promise that the plugin is safe.

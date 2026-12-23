# Tasks

Your project's own commands as buttons: `just`, npm and `make`. For the starter app.

From a checkout of this repository:

```sh
moonframe mod link examples/plugins/tasks
```

- It reads the `justfile`, `package.json` and `Makefile` at the project's root,
  again as they change. Recipes that need an argument, and private ones, are
  left out. A `packageManager` of pnpm, yarn or bun is used.
- Click one to run it; click it again for what it said, or stop it.

**It runs commands on your computer**, in your login shell, with your access, so
the app asks before it installs. It runs only what those files name, only when
you click, and no other plugin can press its buttons. Click only in projects you
trust, as you would type the command.

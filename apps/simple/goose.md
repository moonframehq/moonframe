# Goose in Simple

Install the [Goose CLI](https://github.com/aaif-goose/goose#use-goose)
and run `goose configure` in a terminal to choose a provider and model.
If Simple shows agent setup, **Copy command** gives you the installer.
After installation, click **Look again** or open a new chat. Choose **Goose**
under the message box. Simple remembers your choice on this computer.

Simple checks `goose acp --help` on its search path. If Goose is missing
or lacks ACP, it stays out of the picker. If the command works only in
your shell, put the CLI on Simple’s path and restart Simple. Discovery
doesn’t verify your model credentials.

Simple starts `goose acp` through Sheprd’s custom command support in the
chat’s folder. New sessions start in Goose’s `approve` mode. Simple’s rules
for automatically allowing work on the chat’s own window still apply.
Goose manages its own credentials and session history. After a restart,
continuing a stopped chat requires Goose to load the saved session.

Goose runs locally. To change between Goose and another agent, start a
new chat. Sheprd’s live agent switching is unavailable for custom commands.

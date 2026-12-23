-- A ready-made sign-in for GitHub or GitLab, drawn from the provider's
-- `auth` with `sign-in`: a device code to enter on the forge's site, the
-- CLI's own sign-in, or a pasted token; and who is signed in, with Sign
-- out. Its buttons talk to the provider directly, so the mod drawing it
-- must be in that provider's `[settings] accounts`. Put it in any
-- container: a `dialog`, a popover, a settings page.

local sign_in = use "sign-in"

type Props = {
	forge: any,
	provider: string?,
	done: any,
}

local SOURCES = {
	saved = "Signed in from this app",
	env = "From the environment (GH_TOKEN, GITHUB_TOKEN or GITLAB_TOKEN)",
	cli = "With the CLI's own sign-in",
}

return component {
	title = "Forge Sign-in",
	category = "Git",
	icon = "key-round",
	description = "Sign in to GitHub or GitLab from the provider's state: a device code with Open and Copy, the gh/glab sign-in, a pasted token; who is signed in and Sign out.",
	when = "The body of the app's own sign-in, opened from `forge-account` or a settings page. For any other service use `sign-in`.",
	props = {
		["forge"] = "`app.github` or `app.gitlab`",
		["provider"] = "github (default) | gitlab: the provider its buttons talk to",
		["done"] = "sent to the drawing mod, with `login`, once signed in",
	},
	example = {
		forge = {
			available = false,
			reason = "not signed in to GitHub",
			host = "github.com",
			auth = {
				status = "pending",
				host = "github.com",
				device = true,
				cli = true,
				code = "WDJB-MJHT",
				url = "https://github.com/login/device",
			},
		},
		provider = "github",
	},

	build = function(props: Props)
		local provider = props.provider or "github"
		local gitlab = provider == "gitlab"
		local title = if gitlab then "GitLab" else "GitHub"
		local cli = if gitlab then "glab" else "gh"
		local env = if gitlab then "GITLAB_TOKEN" else "GH_TOKEN"
		local forge = props.forge or {}
		local auth = forge.auth and table.clone(forge.auth)
		local host = (auth and auth.host) or (if gitlab then "gitlab.com" else "github.com")
		if auth and auth.status == "signed_in" then
			auth.detail = `{SOURCES[auth.source or "saved"] or ""} · {host}`
			auth.fixed = auth.source == "env"
			auth.picture = forge.viewer and forge.viewer.avatar_path
		end
		local methods: { any } = {}
		if auth and auth.device then
			table.insert(methods, { kind = "device", label = `Sign in with {title}`, icon = `brand-{provider}` })
		end
		if auth and auth.cli then
			table.insert(methods, { kind = "cli", label = `Use {cli}'s sign-in` })
		end
		table.insert(methods, {
			kind = "token",
			label = "Paste a token",
			about = `A personal access token for {host}. You can also run {cli} auth login in a terminal, or set {env}.`,
			help = {
				label = "Make a token",
				url = if gitlab then `https://{host}/-/user_settings/personal_access_tokens` else "https://github.com/settings/tokens",
			},
		})
		return sign_in {
			id = `forge-{provider}`,
			name = title,
			icon = `brand-{provider}`,
			about = `Sign in to {title} to see pull requests, checks and issues for this repository.`,
			auth = auth,
			methods = methods,
			to = `provider:{provider}`,
			done = props.done,
		}
	end,
}

-- What this provider publishes, as `app.about` (`just provider-types`
-- copies it into types/moonframe.d.luau). published.json is an example the
-- check and the provider's tests hold it to.

export type Published = {
	-- The app's own version, "1.11.0".
	app: string,
	-- That of the Moonframe it is built on.
	moonframe: string,
	-- "macOS 26.2 Tahoe, Apple M1 Pro, 32 GB RAM"; nil in a build without the
	-- `system` capability.
	system: string?,
}

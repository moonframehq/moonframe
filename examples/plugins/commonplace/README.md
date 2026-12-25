# Commonplace

Your notes, journal and wiki as an app in Simple's activity bar, from the same
vault as [Commonplace](../../../apps/commonplace).

```sh
moonframe --profile simple mod link examples/plugins/commonplace
moonframe --profile simple mod remove commonplace
```

It opens the vault last chosen in Commonplace (**File > Choose Vault Folder…**),
or `~/Commonplace`. Both apps can be open at once: an edit in one shows in the
other, two edits of one note are merged, and where they clash the second is
kept in a copy beside the note. While Commonplace's agent works on the wiki,
Simple leaves the wiki's pages alone until it ends.

The agent, its briefings and choosing the vault stay in Commonplace.

The mod, the components and the style are made from the view Moonbase embeds.
Edit [those](../../../apps/moonbase/crates/moonbase/embed) and run
`just commonplace-plugin`.

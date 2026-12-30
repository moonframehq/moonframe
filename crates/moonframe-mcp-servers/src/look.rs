//! How the servers with a preset show in the app, by their preset's id. One
//! without a look here shows as any other server does: by its address.

pub(crate) struct Look {
    preset: &'static str,
    pub(crate) icon: &'static str,
    pub(crate) color: &'static str,
    /// What a chat can do with it.
    pub(crate) about: &'static str,
}

const LOOKS: &[Look] = &[
    // keep-sorted start
    Look {
        preset: "linear",
        icon: "square-kanban",
        color: "#5e6ad2",
        about: "Find, create and update issues and projects",
    },
    Look {
        preset: "notion",
        icon: "notebook-text",
        color: "#8b949e",
        about: "Search, read and write pages",
    },
    // keep-sorted end
];

pub(crate) fn look(preset: &str) -> Option<&'static Look> {
    LOOKS.iter().find(|look| look.preset == preset)
}

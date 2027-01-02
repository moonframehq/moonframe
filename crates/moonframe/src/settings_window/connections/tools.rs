//! The selected connection's tool permissions. Page long inventories so a
//! large server doesn't build hundreds of buttons on each settings frame.

use {
    super::*,
    moonframe_connections::{Permission, ToolAction, ToolRules, ToolSettings},
    std::collections::BTreeSet,
};

const PAGE: usize = 8;

#[derive(Default)]
pub(super) struct Panel {
    page: Option<(String, usize)>,
    pending: Option<String>,
}

impl ConnectionsPage {
    fn configure(&mut self, binding: &str, action: ToolAction, cx: &mut Context<Self>) {
        let Some((service, id)) = self.selected.clone() else {
            return;
        };
        if self.tools.pending.is_some()
            || self
                .shown()
                .and_then(|row| row.tools.as_ref())
                .is_none_or(|tools| tools.binding != binding)
        {
            return;
        }
        self.problem = None;
        self.confirm = false;
        self.tools.pending = Some(binding.to_owned());
        let key = (service.clone(), id.clone());
        let connections = self.connections.clone();
        let binding = binding.to_owned();
        self.on_thread(
            move || connections.configure_tools(&service, &id, &binding, action),
            move |this, result, cx| {
                this.tools.pending = None;
                if let Err(why) =
                    result.unwrap_or_else(|| Err("The tool settings request stopped.".to_owned()))
                {
                    this.problem = Some(Problem {
                        key,
                        adding: false,
                        why,
                    });
                }
                this.read(cx);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn tool_settings(
        &self,
        connection: &Connection,
        tools: &ToolSettings,
        cx: &Context<Self>,
    ) -> Div {
        let binding = tools.binding.clone();
        let waiting = self.tools.pending.as_ref() == Some(&binding);
        let ready = connection.on == Some(true) && connection.state == State::Connected;
        let mut panel = div().flex_none().pt_5().flex().flex_col().gap_2().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Tool permissions"),
        );
        let rules = match &tools.rules {
            Ok(rules) => rules,
            Err(problem) => {
                return panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(problem.clone()),
                );
            },
        };
        panel = panel
            .child(muted("Applies to all chats using this connection. Ask blocks each call until you approve it. Deny hides and blocks the tool.", cx))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Default for tools without an override"))
            .child(self.choices(&binding, None, rules, 0, cx));
        if ready {
            let label = match (tools.command, tools.names.is_some()) {
                (true, _) => "Run command to list tools",
                (false, true) => "Refresh tools",
                (false, false) => "List tools",
            };
            let handle = binding.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("discover-tools")
                            .debug_selector(|| "discover-tools".to_owned())
                            .small()
                            .outline()
                            .label(label)
                            .disabled(self.busy || self.tools.pending.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.configure(&handle, ToolAction::Discover, cx)
                            })),
                    )
                    .when(waiting, |row| {
                        row.child(
                            muted("Updating…", cx).debug_selector(|| "tool-pending".to_owned()),
                        )
                    }),
            );
        } else {
            panel = panel.child(muted(
                "Turn on the connection and sign in to list tools.",
                cx,
            ));
        }
        let names = names(tools.names.as_deref(), rules);
        if names.is_empty() {
            return panel.when(tools.names.is_some(), |panel| {
                panel.child(muted("This server listed no tools.", cx))
            });
        }
        let pages = names.len().div_ceil(PAGE);
        let page = self
            .tools
            .page
            .as_ref()
            .filter(|(key, _)| key == &binding)
            .map_or(0, |(_, page)| (*page).min(pages - 1));
        if pages > 1 {
            let go = |id, label, target: usize| {
                let key = binding.clone();
                Button::new(id)
                    .xsmall()
                    .outline()
                    .label(label)
                    .disabled(page == target)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.page = Some((key.clone(), target));
                        cx.notify();
                    }))
            };
            panel = panel.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(go("prev-tools", "Previous", page.saturating_sub(1)))
                    .child(muted(format!("{} / {pages}", page + 1), cx))
                    .child(go("next-tools", "Next", (page + 1).min(pages - 1))),
            );
        }
        for (index, name) in names.into_iter().skip(page * PAGE).take(PAGE).enumerate() {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.to_owned()),
                    )
                    .child(self.choices(&binding, Some(name), rules, index + 1, cx)),
            );
        }
        panel
    }

    fn choices(
        &self,
        binding: &str,
        tool: Option<&str>,
        rules: &ToolRules,
        row: usize,
        cx: &Context<Self>,
    ) -> Div {
        let current = match tool {
            Some(name) => rules.overrides.get(name).copied(),
            None => Some(rules.default),
        };
        let choices = [
            ("Allow", Some(Permission::Allow)),
            ("Ask", Some(Permission::Ask)),
            ("Deny", Some(Permission::Deny)),
            ("Default", None),
        ];
        let mut group = div().flex().flex_wrap().gap_1();
        for (label, permission) in choices {
            let action = match (tool, permission) {
                (None, Some(permission)) => ToolAction::Default(permission),
                (Some(name), permission) => ToolAction::Override(name.to_owned(), permission),
                (None, None) => continue,
            };
            let key = binding.to_owned();
            let button = Button::new((label, row))
                .debug_selector(move || format!("tool-{row}-{label}"))
                .small()
                .px(px(8.))
                .label(if permission.is_none() {
                    match rules.default {
                        Permission::Allow => "Default (Allow)",
                        Permission::Ask => "Default (Ask)",
                        Permission::Deny => "Default (Deny)",
                    }
                } else {
                    label
                })
                .disabled(self.busy || self.tools.pending.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.configure(&key, action.clone(), cx);
                }));
            group = group.child(if current == permission {
                button.primary()
            } else {
                button.outline()
            });
        }
        group
    }
}

/// Even offline, a saved override can be reviewed or reset.
fn names<'a>(inventory: Option<&'a [String]>, rules: &'a ToolRules) -> BTreeSet<&'a str> {
    inventory
        .into_iter()
        .flatten()
        .chain(rules.overrides.keys())
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Permission, ToolRules, names};

    #[test]
    fn saved_overrides_survive_missing_or_changed_inventory() {
        let mut rules = ToolRules::default();
        rules.overrides.insert("send".to_owned(), Permission::Deny);
        assert!(names(None, &rules).contains("send"));
        let inventory = ["read".to_owned(), "send".to_owned()];
        assert_eq!(
            names(Some(&inventory), &rules)
                .into_iter()
                .collect::<Vec<_>>(),
            ["read", "send"]
        );
    }
}

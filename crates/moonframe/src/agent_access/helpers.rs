//! A helper can pick only from the actual local messages and fields reviewed
//! by the user. No app pass, provider, command, file or child-chat capability.
mod model;

use {
    crate::{
        agent_access::{WAIT, agreed, unasked},
        app::{Chosen, Which, Windows},
        presence::{self, Plan},
    },
    moonframe_chat::helpers::{Task, Worker},
    moonframe_core::{Acting, Action, ViewAct, agent_mod},
    serde::Deserialize,
    serde_json::{Value, json},
    std::collections::BTreeSet,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    #[serde(rename = "mod")]
    target: String,
    #[serde(default)]
    tasks: Vec<Assignment>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    name: String,
    task: String,
    controls: Vec<Control>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    #[serde(rename = "ref")]
    reference: String,
    action: String,
}

pub(super) fn schema() -> Value {
    json!({
        "name":"helpers",
        "description":"In Simple, propose up to five concurrent Claude Haiku helpers in your own visible window. First look at it. Assign short unique names, tasks and disjoint existing control refs from look. Only local click or fill. Leave final decisions, sending, shipping and controls that ask to the user. Simple shows the proposal for one approval. Omit tasks for status.",
        "inputSchema":{"type":"object","required":["mod"],"properties":{
            "mod":{"type":"string"},
            "tasks":{"type":"array","maxItems":5,"items":{"type":"object","required":["name","task","controls"],"properties":{
                "name":{"type":"string"},"task":{"type":"string","maxLength":240,"description":"One short sentence. Do not repeat the control list."},
                "controls":{"type":"array","maxItems":10,"items":{"type":"object","required":["ref","action"],"properties":{
                    "ref":{"type":"string"},"action":{"enum":["click","fill"],"type":"string"}
                }}}
            }}}
        }}
    })
}

pub(super) fn local(who: &str) -> bool {
    who.strip_prefix("window-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn validate(who: &str, proposal: &Proposal) -> Result<(), String> {
    if !local(who)
        || proposal.target.split('#').next() != Some(who)
        || proposal.target.contains('/')
    {
        return Err("Only your own numbered Simple window can be shared".into());
    }
    if proposal.tasks.len() > 5 {
        return Err("At most five helpers".into());
    }
    let mut names = BTreeSet::new();
    let mut refs = BTreeSet::new();
    for a in &proposal.tasks {
        if presence::looks::name(&a.name)? != a.name || !names.insert(a.name.to_lowercase()) {
            return Err("Choose distinct short names".into());
        }
        if a.task.trim().is_empty()
            || a.task.chars().count() > 240
            || a.task.chars().any(char::is_control)
            || a.controls.len() > 10
        {
            return Err("Each helper needs a short task and at most ten controls".into());
        }
        for c in &a.controls {
            if !matches!(c.action.as_str(), "click" | "fill") || !refs.insert(&c.reference) {
                return Err("Assign each control once, for click or fill".into());
            }
        }
    }
    Ok(())
}

struct Grant {
    node: moonframe_core::ViewNode,
    label: String,
    plan: Plan,
}

fn allowed(plan: &Plan, target: &str) -> bool {
    if plan.secret || plan.asks.is_some() {
        return false;
    }
    match &plan.acting {
        Acting::Send {
            owner,
            action: Action::Send { to: None, .. },
        }
        | Acting::Fill {
            owner,
            to: None,
            change: Some(_),
            ..
        } => agent_mod(owner) == target,
        _ => false,
    }
}

pub(super) fn propose(windows: &Windows, who: &str, proposal: Proposal) -> Result<String, String> {
    validate(who, &proposal)?;
    if proposal.tasks.is_empty() {
        return windows.helpers.propose(who, proposal.target, vec![]);
    }
    presence::still_may_act(who)?;
    unasked()?;
    let ((target, assignments), chosen) = windows.on(
        Which::Showing(proposal.target.clone()),
        WAIT,
        move |app, _, cx| {
            let (target, _) = app.agent_view(&proposal.target)?;
            let tree = app.read_view(&target, &|o| agent_mod(o) == target, cx)?;
            let mut assignments = Vec::new();
            let mut used = Vec::new();
            for a in proposal.tasks {
                let mut grants = Vec::new();
                for c in a.controls {
                    let node = tree
                        .nodes
                        .iter()
                        .find(|n| n.reference == c.reference)
                        .ok_or("Unknown control. Look again")?;
                    let act = ViewAct::named(&c.action, Some(String::new()))?;
                    let plan = app.agent_plan(&target, &c.reference, &act, cx)?;
                    if !allowed(&plan, &target) || used.contains(&plan) {
                        return Err(format!(
                            "{} is shared, protected or outside this window",
                            c.reference
                        ));
                    }
                    used.push(plan.clone());
                    let title = if node.role == "textbox" {
                        tree.nodes
                            .iter()
                            .take_while(|n| n.reference != node.reference)
                            .last()
                            .filter(|n| n.role == "text")
                            .map_or(&node.name, |n| &n.name)
                    } else {
                        &node.name
                    };
                    let label = format!("{} {} [{}]", c.action, title, c.reference);
                    grants.push(Grant {
                        node: node.clone(),
                        label,
                        plan,
                    });
                }
                assignments.push((a.name, a.task, grants));
            }
            Ok((target, assignments))
        },
    )?;
    let tasks = assignments
        .into_iter()
        .enumerate()
        .map(|(slot, (name, task, grants))| {
            let job = Job {
                windows: windows.clone(),
                chosen,
                target: target.clone(),
                parent: who.into(),
                slot,
                name: name.clone(),
                task: task.clone(),
                grants,
            };
            Task {
                name,
                task,
                actions: job.grants.iter().map(|g| g.plan.acting.clone()).collect(),
                controls: job.grants.iter().map(|g| g.label.clone()).collect(),
                run: Box::new(move |worker| job.run(worker)),
            }
        })
        .collect();
    windows.helpers.propose(who, target, tasks)
}

struct Job {
    windows: Windows,
    chosen: Chosen,
    target: String,
    parent: String,
    slot: usize,
    name: String,
    task: String,
    grants: Vec<Grant>,
}

impl Job {
    fn run(&self, worker: &Worker) -> Result<String, String> {
        let who = format!("helper:{}:{}:{}", self.slot, self.name, worker.id);
        let mut done = BTreeSet::new();
        let mut completed = Vec::new();
        let mut reporting = None;
        let mut notes = String::new();
        'again: for _ in 0..8 {
            let (version, guidance) = worker.instructions()?;
            let target = self.target.clone();
            let (view, _) = self
                .windows
                .on(Which::At(self.chosen), WAIT, move |app, _, cx| {
                    app.agent_view(&target)?;
                    Ok(app
                        .read_view(&target, &|o| agent_mod(o) == target, cx)?
                        .lines())
                })?;
            let controls: Vec<_> = self
                .grants
                .iter()
                .enumerate()
                .filter(|(i, _)| !done.contains(i))
                .map(|(i, g)| json!({"index":i,"control":g.label}))
                .collect();
            // A report is based on the actual view after the actions. New
            // guidance supersedes a report in flight and can use unused grants.
            let report = reporting == Some(version);
            worker.progress(if report {
                "Checking the result"
            } else {
                "Reading the window"
            });
            let prompt = json!({
                "task":self.task, "guidance":guidance, "window":view,
                "available":if report { Vec::new() } else { controls },
                "completed":completed, "report_only":report, "prior_notes":notes,
            });
            let answer = model::ask(&prompt, &worker.ticket, version);
            if !worker.ticket.valid(version) {
                continue;
            }
            let answer = answer?;
            let before = done.len();
            for step in answer.steps {
                if !worker.ticket.valid(version) {
                    continue 'again;
                }
                let grant = self
                    .grants
                    .get(step.index)
                    .filter(|_| !done.contains(&step.index))
                    .ok_or("Unassigned or repeated action")?;
                let result = self.act(worker, version, &who, grant, step.value);
                if result.is_err() && !worker.ticket.valid(version) {
                    continue 'again;
                }
                result?;
                done.insert(step.index);
                completed.push(grant.label.clone());
                worker.acted(&grant.label);
            }
            if done.len() != before {
                notes = answer.result.chars().take(800).collect();
                reporting = Some(version);
                continue;
            }
            if worker.ticket.valid(version) {
                let remaining = self.grants.len().saturating_sub(done.len());
                if remaining > 0 {
                    return Ok(format!(
                        "{} of {} controls used. {}",
                        done.len(),
                        self.grants.len(),
                        answer.result
                    ));
                }
                return Ok(answer.result);
            }
        }
        Err("Too many changes of direction".into())
    }

    fn act(
        &self,
        worker: &Worker,
        version: u64,
        who: &str,
        grant: &Grant,
        value: String,
    ) -> Result<(), String> {
        presence::still_may_act(&self.parent)?;
        presence::may_act(who)?;
        unasked()?;
        let mut expected = grant.plan.clone();
        let act = match &mut expected.acting {
            Acting::Fill { text, .. } if value.len() <= 4000 => {
                text.clone_from(&value);
                ViewAct::Fill(value)
            },
            Acting::Send { .. } if value.is_empty() => ViewAct::Click,
            _ => return Err("Invalid value for this control".into()),
        };
        let (id, target, reference, action) = (
            who.to_owned(),
            self.target.clone(),
            grant.node.reference.clone(),
            act.clone(),
        );
        let node = grant.node.clone();
        let stop = worker.pointer_stop();
        let ticket = worker.ticket.clone();
        let ((plan, seen), _) =
            self.windows
                .on(Which::At(self.chosen), WAIT, move |app, _, cx| {
                    let view = app.read_view(&target, &|o| agent_mod(o) == target, cx)?;
                    if !view.nodes.contains(&node)
                        || app.agent_plan(&target, &reference, &action, cx)? != expected
                    {
                        return Err("The approved control changed".into());
                    }
                    if !ticket.valid(version) {
                        return Err("Stopped or redirected".into());
                    }
                    let going = app.agent_goes(&id, &target, &reference, &action, cx)?;
                    app.presence.on_stop(&id, stop);
                    Ok(going)
                })?;
        let original = grant.node.clone();
        let agreed = agreed(&self.windows, self.chosen, who, &plan, None, seen);
        let (id, target, reference, parent, ticket) = (
            who.to_owned(),
            self.target.clone(),
            grant.node.reference.clone(),
            self.parent.clone(),
            worker.ticket.clone(),
        );
        self.windows
            .on(Which::At(self.chosen), WAIT, move |app, window, cx| {
                let ready = agreed.and_then(|()| {
                    if !ticket.valid(version) {
                        return Err("Stopped or redirected".into());
                    }
                    presence::still_may_act(&parent)?;
                    unasked()?;
                    let view = app.read_view(&target, &|o| agent_mod(o) == target, cx)?;
                    if !view.nodes.contains(&original) {
                        return Err("The approved control changed".into());
                    }
                    Ok(())
                });
                if let Err(error) = ready {
                    app.agent_rests(cx);
                    return Err(error);
                }
                app.agent_acts(&id, (&target, &reference, &act), &plan, window, cx)
            })?;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            agent_access::{
                helpers::{Proposal, allowed, validate},
                tools_for,
            },
            presence::Plan,
        },
        moonframe_core::{Acting, Action, Data},
        serde_json::json,
    };

    #[test]
    fn only_the_parent_can_propose_disjoint_window_controls() {
        let request = |name: &str, action: &str| json!({"name":name,"task":"Check","controls":[{"ref":"e0","action":action}]});
        let proposal = |tasks| {
            serde_json::from_value::<Proposal>(json!({"mod":"window-8#shown","tasks":tasks}))
                .unwrap()
        };
        let own = proposal(vec![request("One", "click")]);
        assert!(validate("window-8", &own).is_ok());
        for outsider in [
            "",
            "window-9",
            "helper:0:One:123",
            "shell",
            "window-8#shown",
        ] {
            assert!(validate(outsider, &own).is_err());
            assert_eq!(
                tools_for(outsider).to_string().contains("\"helpers\""),
                outsider == "window-9"
            );
        }
        assert!(
            validate(
                "window-8",
                &proposal(vec![request("One", "click"), request("Two", "click")])
            )
            .is_err()
        );
        assert!(validate("window-8", &proposal(vec![request("One", "press")])).is_err());
        assert!(
            serde_json::from_str::<crate::agent_access::helpers::model::Answer>(
                r#"{"steps":[],"result":"ok","helpers":[]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn no_questions_secrets_sibling_mods_or_provider_messages() {
        let mut plan = Plan {
            acting: Acting::Send {
                owner: "window-1#shown/checkbox#a".into(),
                action: Action::Send {
                    to: None,
                    msg: Data::Bool(true),
                },
            },
            typed: None,
            secret: false,
            asks: None,
            yes: None,
        };
        assert!(allowed(&plan, "window-1#shown"));
        assert!(!allowed(&plan, "window-1#other"));
        plan.asks = Some("Continue?".into());
        assert!(!allowed(&plan, "window-1#shown"));
        plan.asks = None;
        plan.secret = true;
        assert!(!allowed(&plan, "window-1#shown"));
        plan.secret = false;
        plan.acting = Acting::Send {
            owner: "window-1#shown".into(),
            action: Action::Send {
                to: Some("provider:chat".into()),
                msg: Data::Nil,
            },
        };
        assert!(!allowed(&plan, "window-1#shown"));
    }
}

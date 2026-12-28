//! Linear, over its GraphQL API. Any query reads. A change is one of three
//! mutations, word for word, so that nothing here has to read GraphQL to
//! tell the user what it does, and each can be undone: none deletes.

use {
    super::{Call, Method, Need, Sends, Service},
    serde_json::{Map, Value},
};

pub(super) const LINEAR: Service = Service {
    id: "linear",
    name: "Linear",
    icon: "square-kanban",
    about: "Show your issues, and change them once you approve",
    access: "It can read what your Linear key gives access to: issues, projects and who is in your teams. The Linear app then changes what you click in it. Anything else asks you before each change.",
    origin: "https://api.linear.app",
    sends: Sends::Key,
    paths: &[(Method::Post, "/graphql")],
    help: ("Make a key", "https://linear.app/settings/account/security"),
    hint: "lin_api_…",
    check: "/graphql",
    check_body: Some(r#"{"query":"{ viewer { email } }"}"#),
    login: |answer| {
        answer["data"]["viewer"]["email"]
            .as_str()
            .map(str::to_owned)
    },
    need,
    by_click: true,
    guide: "Linear's GraphQL API: POST /graphql with body { query, variables }, every value in `variables`. `issues(first: 50, filter: $filter)` with $filter: IssueFilter finds issues, `issue(id: \"APP-12\")` reads one, `teams` has each team's `states`, `members`, `labels` and `projects`, whose ids changes take. Ask for at most 50 at a time and few nested lists: large queries are refused. Three mutations are taken, exactly as written here, and each asks the user first: `mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }` with an identifier such as APP-12 as `id`, `mutation($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { identifier url } } }`, `mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success } }` with an identifier as `issueId`.",
};

const UPDATE: &str = "mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }";
const CREATE: &str = "mutation($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { identifier url } } }";
const COMMENT: &str =
    "mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success } }";

/// What an issue's change may set, and what the user is told it is. Not what
/// moves it to the trash or another team.
const FIELDS: &[(&str, &str)] = &[
    // keep-sorted start
    ("addedLabelIds", "labels"),
    ("assigneeId", "assignee"),
    ("cycleId", "cycle"),
    ("description", "description"),
    ("dueDate", "due date"),
    ("estimate", "estimate"),
    ("parentId", "parent"),
    ("priority", "priority"),
    ("projectId", "project"),
    ("removedLabelIds", "labels"),
    ("stateId", "status"),
    ("title", "title"),
    // keep-sorted end
];

/// And what a new one may have besides.
const NEW: &[&str] = &["labelIds", "teamId"];

fn need(call: &Call) -> Result<Need, String> {
    let body = (call.body.as_ref())
        .and_then(Value::as_object)
        .ok_or("needs a `body` with `query`")?;
    let query = body
        .get("query")
        .and_then(Value::as_str)
        .ok_or("needs a `body.query`")?;
    only(body, "the body", |key| matches!(key, "query" | "variables"))?;
    let words = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let none = Map::new();
    let variables = (body.get("variables"))
        .and_then(Value::as_object)
        .unwrap_or(&none);
    match words.as_str() {
        UPDATE => update(variables),
        CREATE => create(variables),
        COMMENT => comment(variables),
        // Looked for in all of the text, as for GitHub.
        _ if words.contains("mutation") || words.contains("subscription") => Err(format!(
            "changes are made with these only, word for word: {UPDATE} or {CREATE} or {COMMENT}. Put the words you search for in `variables`"
        )),
        _ => Ok(Need::Read),
    }
}

fn update(variables: &Map<String, Value>) -> Result<Need, String> {
    only(variables, "`variables`", |key| {
        matches!(key, "id" | "input")
    })?;
    let issue = identifier(variables.get("id"), "id")?;
    let input = input(variables)?;
    only(input, "`input`", |key| {
        FIELDS.iter().any(|(field, _)| *field == key)
    })?;
    let mut sets: Vec<&str> = Vec::new();
    for (field, name) in FIELDS {
        if input.contains_key(*field) && !sets.contains(name) {
            sets.push(name);
        }
    }
    if sets.is_empty() {
        return Err("`input` changes nothing".to_owned());
    }
    Ok(Need::Change(format!(
        "change the {} of {issue}",
        sets.join(", ")
    )))
}

fn create(variables: &Map<String, Value>) -> Result<Need, String> {
    only(variables, "`variables`", |key| key == "input")?;
    let input = input(variables)?;
    only(input, "`input`", |key| {
        NEW.contains(&key) || FIELDS.iter().any(|(field, _)| *field == key)
    })?;
    for key in ["teamId", "title"] {
        if input
            .get(key)
            .and_then(Value::as_str)
            .is_none_or(|text| text.trim().is_empty())
        {
            return Err(format!("a new issue needs `input.{key}`"));
        }
    }
    Ok(Need::Change("create an issue".to_owned()))
}

fn comment(variables: &Map<String, Value>) -> Result<Need, String> {
    only(variables, "`variables`", |key| key == "input")?;
    let input = input(variables)?;
    only(input, "`input`", |key| matches!(key, "body" | "issueId"))?;
    let issue = identifier(input.get("issueId"), "input.issueId")?;
    if input
        .get("body")
        .and_then(Value::as_str)
        .is_none_or(|text| text.trim().is_empty())
    {
        return Err("a comment needs `input.body`".to_owned());
    }
    Ok(Need::Change(format!("comment on {issue}")))
}

fn input(variables: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    variables
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(|| "needs `variables.input`".to_owned())
}

/// `APP-12`: what the user knows the issue by. Its opaque id says nothing in
/// a question to them.
fn identifier<'a>(value: Option<&'a Value>, key: &str) -> Result<&'a str, String> {
    value
        .and_then(Value::as_str)
        .filter(|text| {
            text.len() <= 40
                && text.split_once('-').is_some_and(|(team, number)| {
                    !team.is_empty()
                        && team.bytes().all(|byte| byte.is_ascii_alphanumeric())
                        && !number.is_empty()
                        && number.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
        .ok_or_else(|| format!("`variables.{key}` is the issue's identifier, such as APP-12"))
}

fn only(
    fields: &Map<String, Value>,
    whose: &str,
    known: impl Fn(&str) -> bool,
) -> Result<(), String> {
    match fields.keys().find(|key| !known(key)) {
        Some(key) => Err(format!("{whose} takes no `{key}`")),
        None => Ok(()),
    }
}

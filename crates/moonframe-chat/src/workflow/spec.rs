//! Portable, data-only workflow format. Substitution is a single pass over
//! instructions, never over an inserted value. Checks never invoke commands.
use {
    anyhow::{Context, Result, ensure},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::collections::{BTreeMap, BTreeSet},
};

pub(super) const LIMIT: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Spec {
    pub version: u8,
    pub title: String,
    pub instructions: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub connections: Vec<String>,
    /// Required top-level fields in the JSON response. Empty accepts text.
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub retries: u8,
}

fn identifier(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn distinct(names: &[String]) -> bool {
    names.len() <= 32 && names.iter().collect::<BTreeSet<_>>().len() == names.len()
}

impl Spec {
    pub fn parse(raw: &str) -> Result<Self> {
        ensure!(raw.len() <= LIMIT, "Workflow exceeds 64 KiB");
        let spec: Self = serde_json::from_str(raw).context("Invalid workflow JSON")?;
        spec.parameters()?;
        Ok(spec)
    }

    pub fn parameters(&self) -> Result<BTreeMap<String, Option<String>>> {
        ensure!(self.version == 1, "Expected workflow version 1");
        ensure!(
            !self.title.trim().is_empty()
                && self.title.len() <= 160
                && !self.title.chars().any(char::is_control),
            "Give the workflow a short, single-line title"
        );
        ensure!(
            !self.instructions.trim().is_empty(),
            "Write instructions first"
        );
        ensure!(self.retries <= 3, "Use 0 to 3 retries");
        ensure!(
            self.agent.is_empty() || identifier(&self.agent),
            "Invalid agent ID"
        );
        ensure!(
            self.model.len() <= 512
                && !self.model.chars().any(char::is_control)
                && (self.model.is_empty() || !self.agent.is_empty()),
            "Choose an agent for the model"
        );
        ensure!(
            distinct(&self.fields) && self.fields.iter().all(|n| identifier(n)),
            "Use distinct JSON field names"
        );
        ensure!(
            distinct(&self.connections)
                && self.connections.iter().all(|n| {
                    n.split_once(':').is_some_and(|(kind, name)| {
                        matches!(kind, "account" | "mcp")
                            && !name.trim().is_empty()
                            && name.len() <= 128
                            && !name.contains([',', '\n', '\r'])
                    })
                }),
            "List distinct connections as account:id or mcp:name"
        );
        ensure!(
            serde_json::to_vec_pretty(self)?.len() <= LIMIT,
            "Workflow exceeds 64 KiB"
        );
        let mut params = BTreeMap::new();
        self.expand(|name, default| {
            let value = default.map(str::to_owned);
            if let Some(previous) = params.insert(name.to_owned(), value.clone()) {
                ensure!(previous == value, "Conflicting defaults for {name}");
            }
            Ok(String::new())
        })?;
        ensure!(params.len() <= 32, "Use at most 32 parameters");
        Ok(params)
    }

    fn expand(
        &self,
        mut value: impl FnMut(&str, Option<&str>) -> Result<String>,
    ) -> Result<String> {
        let mut rest = self.instructions.as_str();
        let mut out = String::new();
        while let Some((before, slot)) = rest.split_once("{{") {
            let (slot, tail) = slot.split_once("}}").context("Unclosed parameter")?;
            let (name, default) = slot
                .split_once('=')
                .map_or((slot, None), |(n, d)| (n, Some(d)));
            let name = name.trim();
            ensure!(
                identifier(name),
                "Use letters, digits, dots, hyphens or underscores in parameter names"
            );
            out.push_str(before);
            out.push_str(&value(name, default)?);
            ensure!(out.len() <= LIMIT, "Expanded instructions exceed 64 KiB");
            rest = tail;
        }
        out.push_str(rest);
        Ok(out)
    }

    pub fn prompt(&self, values: &BTreeMap<String, String>) -> Result<String> {
        let parameters = self.parameters()?;
        for name in values.keys() {
            ensure!(parameters.contains_key(name), "Unknown parameter {name}");
        }
        let body = self.expand(|name, default| {
            values
                .get(name)
                .map(String::as_str)
                .or(default)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .with_context(|| format!("Fill in {name}"))
        })?;
        // A leading bang or slash in imported text must never run as a command.
        let mut prompt = format!("Workflow — {}\n\n{body}", self.title);
        if !self.fields.is_empty() {
            prompt.push_str(&format!(
                "\n\nReturn only a JSON object. Include non-null fields {}. No Markdown.",
                self.fields.join(", ")
            ));
        }
        ensure!(prompt.len() <= LIMIT, "Expanded instructions exceed 64 KiB");
        Ok(prompt)
    }

    pub fn check(&self, text: &str) -> Result<Value> {
        ensure!(
            !text.trim().is_empty() && text.len() <= LIMIT,
            "Expected a nonempty answer up to 64 KiB"
        );
        if self.fields.is_empty() {
            return Ok(json!(text));
        }
        let output: Value = serde_json::from_str(text).context("Expected a JSON object")?;
        ensure!(output.is_object(), "Expected a JSON object");
        for field in &self.fields {
            ensure!(!output[field].is_null(), "Missing JSON field {field}");
        }
        Ok(output)
    }
}

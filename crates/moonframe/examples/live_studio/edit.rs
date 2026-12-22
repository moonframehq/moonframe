//! Author a stateless label pair. Only this module can construct a Spec.
//! Neither a prompt nor a model response supplies Luau, a target or an action.

use {
    serde_json::{Value, json},
    std::path::Path,
};

// keep-sorted start
#[path = "edit/local.rs"]
mod local;
#[path = "edit/model.rs"]
mod model;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "edit/tests.rs"]
mod tests;
// keep-sorted end

const MIN_WIDTH: u32 = 180;
const MAX_WIDTH: u32 = 420;
const MAX_GAP: u32 = 16;

// Both example crates have serde_json, only one has serde. Keep the wire
// spelling, schema alternatives and Luau tokens in one place.
macro_rules! choices {
    ($name:ident { $($variant:ident => $word:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum $name { $($variant),+ }

        impl $name {
            const WORDS: &'static [&'static str] = &[$($word),+];

            fn parse(value: &Value) -> Result<Self, String> {
                match value.as_str() {
                    $(Some($word) => Ok(Self::$variant),)+
                    _ => Err(format!("Choose one of {}.", Self::WORDS.join(", "))),
                }
            }

            fn word(self) -> &'static str {
                match self { $( Self::$variant => $word, )+ }
            }
        }
    };
}

choices!(Layout {
    // keep-sorted start
    Adaptive => "adaptive",
    Before => "before",
    Below => "below",
    Hidden => "hidden",
    Hide => "hide",
    Inline => "inline",
    // keep-sorted end
});
choices!(Weight { Bold => "bold", Normal => "normal", Semibold => "semibold" });
choices!(Tone { Accent => "accent", Default => "default", Muted => "muted" });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spec {
    layout: Layout,
    minimum: u32,
    weight: Weight,
    tone: Tone,
    gap: u32,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            layout: Layout::Hide,
            minimum: 240,
            weight: Weight::Normal,
            tone: Tone::Muted,
            gap: 4,
        }
    }
}

impl Spec {
    const FIELDS: &[&str] = &["layout", "minimum", "weight", "tone", "gap"];

    pub(crate) fn minimum(&self) -> u32 {
        self.minimum
    }

    pub(crate) fn feature(&self) -> &'static str {
        match self.layout {
            Layout::Hide => "detail",
            Layout::Adaptive => "inline_detail",
            _ => "layout",
        }
    }

    pub(crate) fn json(&self) -> Value {
        json!({
            "layout": self.layout.word(), "minimum": self.minimum,
            "weight": self.weight.word(), "tone": self.tone.word(), "gap": self.gap,
        })
    }

    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        if !value.as_object().is_some_and(|fields| {
            fields.len() == Self::FIELDS.len()
                && Self::FIELDS.iter().all(|k| fields.contains_key(*k))
        }) {
            return Err("Expected only layout, minimum, weight, tone and gap.".into());
        }
        let number = |key: &str| {
            value[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| format!("Use a whole number for {key}."))
        };
        Self {
            layout: Layout::parse(&value["layout"])?,
            minimum: number("minimum")?,
            weight: Weight::parse(&value["weight"])?,
            tone: Tone::parse(&value["tone"])?,
            gap: number("gap")?,
        }
        .validate()
    }

    fn validate(self) -> Result<Self, String> {
        if !(MIN_WIDTH..=MAX_WIDTH).contains(&self.minimum) {
            return Err(format!(
                "Choose a minimum from {MIN_WIDTH} to {MAX_WIDTH} pt."
            ));
        }
        if self.gap > MAX_GAP {
            return Err(format!("Choose a gap from 0 to {MAX_GAP} pt."));
        }
        Ok(self)
    }

    /// Emit the branches the row actually needs. A folder with no detail
    /// gets just its title even in the detail-first layout (no nil holes).
    pub(crate) fn source(&self) -> String {
        let mut code = String::new();
        if matches!(self.layout, Layout::Hide | Layout::Adaptive) {
            code.push_str(&format!("local MINIMUM = {}\n\n", self.minimum));
        }
        code.push_str(
            r#"return component {
	build = function(props)
		if not props or not props.title then
			props = { title = "Title", detail = "Detail", width = 240 }
		end
		local colors = props.palette
		local title = ui.text {
			props.title, truncate = true,
			style = colors and { color = colors.default },
		}
"#,
        );
        let alone = "ui.row { grow = true, title }";
        if self.layout == Layout::Hidden {
            code.push_str(&format!("\t\treturn {alone}\n"));
        } else {
            code.push_str(&format!(
                "\t\tif not props.detail then return {alone} end\n"
            ));
            let feature = match self.layout {
                Layout::Hide => Some("detail"),
                Layout::Adaptive => Some("inline_detail"),
                _ => None,
            };
            if let Some(feature) = feature {
                code.push_str(&format!(
                    r#"		local shared = props.decisionMinimum == MINIMUM and props.decision
		local wide = shared or ui.width_decision {{
			feature = "{feature}", public = true, prop = props.width,
			minimum = MINIMUM, constant = "MINIMUM",
		}}
"#
                ));
            }
            if self.layout == Layout::Hide {
                code.push_str(&format!("\t\tif not wide.shown then return {alone} end\n"));
            }
            let weight = self.weight.word();
            let color = self.tone.word();
            let tone = if self.tone == Tone::Default {
                "normal"
            } else {
                color
            };
            code.push_str(&format!(
                r#"		local detail = ui.text {{
			props.detail, size = "small",
			weight = "{weight}", tone = "{tone}",
			style = colors and {{ color = colors.{color} }},
		}}
		local style = {{ gap = {} }}
"#,
                self.gap
            ));
            let column = "ui.column { grow = true, style = style, title, detail }";
            if self.layout == Layout::Adaptive {
                code.push_str(&format!(
                    "\t\tif not wide.shown then\n\t\t\treturn {column}\n\t\tend\n"
                ));
            }
            if self.layout == Layout::Below {
                code.push_str(&format!("\t\treturn {column}\n"));
            } else {
                let children = if self.layout == Layout::Before {
                    "detail, title"
                } else {
                    "title, detail"
                };
                code.push_str(&format!("\t\treturn ui.row {{ grow = true, align = \"center\", style = style, {children} }}\n"));
            }
        }
        code.push_str("\tend,\n}\n");
        code
    }

    fn explain(&self, width: u32, label: &str) -> String {
        let minimum = self.minimum;
        let narrow = width < minimum;
        let comparison = if narrow {
            "<"
        } else {
            "≥"
        };
        let rule = match self.layout {
            Layout::Hide | Layout::Adaptive => {
                let below = if self.layout == Layout::Hide {
                    "hidden"
                } else {
                    "below the title"
                };
                let rule = if narrow {
                    format!("The {label} is {below}. It appears inline from {minimum} pt.")
                } else {
                    format!("The {label} is inline at {width} pt. Below {minimum} pt it’s {below}.")
                };
                return format!("Pane width {width} {comparison} {minimum} pt. {rule}");
            },
            Layout::Before => "before the title",
            Layout::Below => "below the title",
            Layout::Inline => "after the title",
            Layout::Hidden => "hidden",
        };
        format!("The {label} is {rule} at every width, including {width} pt.")
    }
}

/// Called on a provider worker. A question never needs a model, and a
/// proposal cannot itself grant permission to install or persist anything.
pub(crate) fn plan(
    current: &Spec,
    request: &str,
    width: u32,
    model: Option<&Path>,
) -> Result<(String, Option<Spec>), String> {
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return Err("Pane width is outside the supported range.".into());
    }
    if request.len() > 1024
        || request.trim().is_empty()
        || request
            .chars()
            .any(|c| c.is_control() && !c.is_ascii_whitespace())
    {
        return Err("Enter a request of up to 1024 bytes.".into());
    }
    let words = request.to_lowercase();
    let tokens: Vec<_> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let label = if tokens
        .iter()
        .any(|w| matches!(*w, "time" | "times" | "timestamp" | "timestamps"))
    {
        "message time"
    } else if tokens.iter().any(|w| matches!(*w, "size" | "sizes")) {
        "file size"
    } else {
        "detail"
    };
    if tokens.contains(&"why") || tokens.contains(&"explain") {
        return Ok((current.explain(width, label), None));
    }
    let candidate = match model {
        Some(executable) => model::propose(current, request, width, executable)?,
        None => local::propose(*current, &tokens, request)?,
    };
    if candidate.source() == current.source() {
        return Ok((
            "That rule is already in effect. No source change.".into(),
            None,
        ));
    }
    let answer = format!(
        "{} Detail style is {} weight, {} tone with a {} pt gap.",
        candidate.explain(width, label),
        candidate.weight.word(),
        candidate.tone.word(),
        candidate.gap
    );
    Ok((answer, Some(candidate)))
}

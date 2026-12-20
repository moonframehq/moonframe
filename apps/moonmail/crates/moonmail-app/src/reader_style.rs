// Only reconstruct inert presentation values. WebKit never receives sender
// stylesheets, URLs, custom properties or arbitrary CSS functions.
pub(super) fn color(input: &str) -> Option<String> {
    let value = input.trim();
    if value.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    }) || matches!(value, "transparent" | "white" | "black" | "currentcolor")
    {
        return Some(value.to_owned());
    }
    let (channels, alpha) = if let Some(rest) = value.strip_prefix("rgba(") {
        (rest, true)
    } else {
        (value.strip_prefix("rgb(")?, false)
    };
    let mut parts = channels.strip_suffix(')')?.split(',').map(str::trim);
    let r = parts.next()?.parse::<u8>().ok()?;
    let g = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    let result = if alpha {
        let a = parts.next()?.parse::<f32>().ok()?;
        if !(0.0..=1.0).contains(&a) {
            return None;
        }
        format!("rgba({r},{g},{b},{a})")
    } else {
        format!("rgb({r},{g},{b})")
    };
    parts.next().is_none().then_some(result)
}

fn pixels(value: &str, cap: u16) -> Option<String> {
    if value == "0" {
        return Some("0".into());
    }
    Some(format!(
        "{}px",
        value.strip_suffix("px")?.parse::<u16>().ok()?.min(cap)
    ))
}

fn spacing(value: &str, auto: bool) -> Option<String> {
    let mut values = Vec::new();
    for part in value.split_ascii_whitespace() {
        if values.len() == 4 {
            return None;
        }
        values.push(if auto && part == "auto" {
            "auto".into()
        } else {
            pixels(part, 72)?
        });
    }
    (!values.is_empty()).then(|| values.join(" "))
}

fn border(value: &str) -> Option<String> {
    if matches!(value, "none" | "0") {
        return Some(value.to_owned());
    }
    let mut rest = value.splitn(3, ' ');
    let width = pixels(rest.next()?, 8)?;
    let style = rest.next()?;
    if !matches!(style, "solid" | "dashed" | "dotted" | "double") {
        return None;
    }
    Some(format!("{width} {style} {}", color(rest.next()?)?))
}

fn shadow(value: &str) -> Option<String> {
    let mut rest = value.splitn(4, ' ');
    let x = pixels(rest.next()?, 16)?;
    let y = pixels(rest.next()?, 16)?;
    let blur = pixels(rest.next()?, 24)?;
    Some(format!("{x} {y} {blur} {}", color(rest.next()?)?))
}

fn gradient_direction(part: &str) -> Option<String> {
    let trimmed = part.trim();
    if let Some(deg) = trimmed.strip_suffix("deg") {
        let angle = deg.parse::<i16>().ok()?;
        if (-360..=360).contains(&angle) {
            return Some(format!("{angle}deg"));
        }
        return None;
    }
    let normalized: String = trimmed
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        normalized.as_str(),
        "to top"
            | "to bottom"
            | "to left"
            | "to right"
            | "to top left"
            | "to top right"
            | "to bottom left"
            | "to bottom right"
    )
    .then_some(normalized)
}

fn gradient_stop(part: &str) -> Option<String> {
    let trimmed = part.trim();
    if let Some(c) = color(trimmed) {
        return Some(c);
    }
    // Split `<color> <stop-position>` at the last whitespace outside parentheses
    // so `rgba(1, 2, 3, 0.5) 50%` splits cleanly before `50%`.
    let mut depth = 0u8;
    let mut split_at = None;
    for (idx, b) in trimmed.bytes().enumerate() {
        match b {
            b'(' => depth = depth.saturating_add(1),
            b')' => depth = depth.saturating_sub(1),
            b if b.is_ascii_whitespace() && depth == 0 => split_at = Some(idx),
            _ => {},
        }
    }
    let idx = split_at?;
    let col = color(trimmed[..idx].trim())?;
    let pos_raw = trimmed[idx..].trim();
    let pos = if let Some(pct) = pos_raw.strip_suffix('%') {
        let n = pct.parse::<u16>().ok()?;
        if n > 100 {
            return None;
        }
        format!("{n}%")
    } else {
        pixels(pos_raw, 1200)?
    };
    Some(format!("{col} {pos}"))
}

fn linear_gradient(value: &str) -> Option<String> {
    let inner = value.strip_prefix("linear-gradient(")?.strip_suffix(')')?;
    let mut parts = Vec::new();
    let mut depth = 0u8;
    let mut start = 0usize;
    for (idx, b) in inner.bytes().enumerate() {
        match b {
            b'(' => {
                depth += 1;
                if depth > 1 {
                    return None;
                }
            },
            b')' => {
                depth = depth.checked_sub(1)?;
            },
            b',' if depth == 0 => {
                parts.push(inner[start..idx].trim());
                start = idx + 1;
            },
            _ => {},
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(inner[start..].trim());
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    let mut stop_iter = parts.iter().copied();
    let first = stop_iter.next()?;
    let mut stop_count = 0usize;
    if let Some(dir) = gradient_direction(first) {
        out.push(dir);
    } else {
        out.push(gradient_stop(first)?);
        stop_count += 1;
    }
    for part in stop_iter {
        out.push(gradient_stop(part)?);
        stop_count += 1;
    }
    // GPUI's native linear_gradient primitive supports two color stops; limit
    // sanitized email gradients to two stops so middle colors are never dropped.
    if stop_count != 2 {
        return None;
    }
    Some(format!("linear-gradient({})", out.join(", ")))
}

fn property(name: &str, value: &str) -> Option<String> {
    match (name, value) {
        ("text-align", "left" | "right" | "center" | "justify" | "start" | "end")
        | ("font-weight", "normal" | "bold" | "400" | "500" | "600" | "700" | "800")
        | ("font-style", "italic" | "normal")
        | ("text-decoration", "none" | "underline" | "line-through")
        | ("text-transform", "none" | "uppercase" | "lowercase" | "capitalize")
        | ("vertical-align", "top" | "middle" | "bottom" | "baseline")
        | ("overflow-wrap" | "word-wrap", "normal" | "break-word" | "anywhere")
        | ("word-break", "normal" | "break-all" | "break-word")
        | ("overflow", "visible" | "hidden")
        | ("font-family", "sans-serif" | "serif" | "monospace")
        | ("border-collapse", "collapse" | "separate")
        | ("display", "none" | "block" | "inline-block" | "flex") => Some(value.into()),
        ("letter-spacing", _) => pixels(value, 16),
        ("color" | "background-color", _) => color(value),
        ("background", _) => color(value).or_else(|| linear_gradient(value)),
        ("background-image", _) => linear_gradient(value),
        ("border" | "border-top" | "border-right" | "border-bottom" | "border-left", _) => {
            border(value)
        },
        ("box-shadow", _) => shadow(value),
        ("padding" | "border-radius", _) => spacing(value, false),
        ("margin", _) => spacing(value, true),
        (
            "padding-left" | "padding-right" | "padding-top" | "padding-bottom" | "margin-left"
            | "margin-right" | "margin-top" | "margin-bottom" | "line-height",
            _,
        ) => pixels(value, 96),
        ("width" | "max-width", _) => {
            if let Some(n) = value.strip_suffix('%') {
                Some(format!("{}%", n.parse::<u16>().ok()?.min(100)))
            } else {
                pixels(value, 1200)
            }
        },
        ("font-size", _) => {
            let px = value.strip_suffix("px")?.parse::<u16>().ok()?;
            // Preserve authored sizes at the default 12px reader setting.
            Some(format!("{}rem", f32::from(px.clamp(9, 52)) / 12.0))
        },
        _ => None,
    }
}

pub(super) fn declarations(source: &str) -> Option<String> {
    let mut declarations = Vec::new();
    for declaration in source.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        let value = value
            .strip_suffix("!important")
            .unwrap_or(&value)
            .trim_end();
        if let Some(safe) = property(&name, value) {
            let name = if name == "background" {
                if safe.starts_with("linear-gradient(") {
                    "background-image"
                } else {
                    "background-color"
                }
            } else {
                &name
            };
            declarations.push(format!("{name}:{safe}"));
        }
    }
    (!declarations.is_empty()).then(|| declarations.join(";"))
}

#[cfg(test)]
mod tests {
    use super::declarations;

    #[test]
    fn preserves_safe_linear_gradients_and_rejects_unsafe_backgrounds() {
        assert_eq!(
            declarations("background: linear-gradient(90deg, #1d4ed8, #0ea5e9)"),
            Some("background-image:linear-gradient(90deg, #1d4ed8, #0ea5e9)".into())
        );
        assert_eq!(
            declarations(
                "background-image: linear-gradient(to bottom right, rgba(29, 78, 216, 0.9) 0%, #0ea5e9 100%)"
            ),
            Some(
                "background-image:linear-gradient(to bottom right, rgba(29,78,216,0.9) 0%, #0ea5e9 100%)"
                    .into()
            )
        );
        assert_eq!(
            declarations("background: #ffffff"),
            Some("background-color:#ffffff".into())
        );
        assert_eq!(
            declarations("background: url(https://evil.example/tracker.png)"),
            None
        );
        assert_eq!(
            declarations("background: linear-gradient(90deg, url(https://evil.example), #fff)"),
            None
        );
        assert_eq!(
            declarations("background-image: linear-gradient(90deg, var(--x), #fff)"),
            None
        );
        // Three-stop gradients are rejected rather than silently dropping middle colors.
        assert_eq!(
            declarations("background: linear-gradient(90deg, #ff0000, #00ff00, #0000ff)"),
            None
        );
    }
}

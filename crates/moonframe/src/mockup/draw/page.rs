//! The page the PNGs are shown on: Sheprd's mockup kit when Sheprd serves
//! it (**Pick** sends the choice to the agent, **Annotate** takes notes),
//! else plain cards whose **Pick** copies the choice. One variant shows
//! large; thumbnails, the arrow keys or its letter swap it in place.

use {super::Shot, std::path::Path};

/// The page's script: lays the variants out once the kit has loaded or
/// failed to, one large and the rest as thumbnails. `MOCKUP` is `{ ask,
/// file, variants: [{ id, title, note, width, light, dark }] }`.
const SCRIPT: &str = include_str!("page/page.js");

const STYLE: &str = include_str!("page/page.css");

/// `index.html` in `out`, beside the PNGs, for `file`'s variants.
pub(super) fn write(
    out: &Path,
    file: &Path,
    ask: Option<&str>,
    shots: &[Shot],
) -> Result<std::path::PathBuf, String> {
    let variants: Vec<serde_json::Value> = shots
        .iter()
        .map(|shot| {
            let image = |appearance: &str| {
                shot.files
                    .iter()
                    .find(|(shown, _)| shown == appearance)
                    .and_then(|(_, path)| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
            };
            serde_json::json!({
                "id": shot.letter,
                "title": shot.name,
                "note": shot.note,
                "width": shot.width,
                "light": image("light"),
                "dark": image("dark"),
            })
        })
        .collect();
    let data = serde_json::json!({
        "ask": ask,
        "file": file.display().to_string(),
        "variants": variants,
    });
    // `</script>` in a string would end the script early.
    let data = data.to_string().replace("</", "<\\/");
    let title = escape(ask.unwrap_or("Mockups"));
    let html = format!(
        r#"<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="stylesheet" href="/.herdr/kit.css">
<script src="/.herdr/kit.js"></script>
<style>{STYLE}</style>
<body class="hk"><main class="hk-page">
<div class="mf-top"><h1 id="title"></h1>
<div class="mf-bar hk-segmented">
<button class="hk-button" data-mode="auto" aria-pressed="true">Auto</button>
<button class="hk-button" data-mode="light" aria-pressed="false">Light</button>
<button class="hk-button" data-mode="dark" aria-pressed="false">Dark</button>
</div></div>
<div class="mf-view"><nav id="strip" aria-label="Mockups"></nav><div id="variants"></div></div>
</main>
<script>const MOCKUP = {data};{SCRIPT}</script>
"#
    );
    let page = out.join("index.html");
    std::fs::write(&page, html).map_err(|error| format!("{}: {error}", page.display()))?;
    Ok(page)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_lists_each_variant_and_cannot_be_closed_early() -> Result<(), String> {
        let out = tempfile::tempdir().map_err(|error| error.to_string())?;
        let shots = vec![Shot {
            letter: "A".to_owned(),
            name: "Pills </script>".to_owned(),
            note: Some("Each value in a pill.".to_owned()),
            width: 320.,
            files: vec![
                ("light".to_owned(), out.path().join("a.png")),
                ("dark".to_owned(), out.path().join("a-dark.png")),
            ],
        }];
        let page = write(out.path(), Path::new("/x/m.luau"), Some("a <bar>"), &shots)?;
        let html = std::fs::read_to_string(page).map_err(|error| error.to_string())?;
        assert!(html.contains("<title>a &lt;bar&gt;</title>"));
        assert!(html.contains(r#""light":"a.png""#) && html.contains(r#""dark":"a-dark.png""#));
        assert_eq!(html.matches("</script>").count(), 2, "{html}");
        Ok(())
    }
}

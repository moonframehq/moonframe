//! Where a folder's pages say they come from: the `checked:` date each
//! carries and whether it links a `raw/` source, for the wiki's lint
//! (plans/commonplace.md 7.4, the answer to drift).

use {super::Index, crate::Error, rusqlite::params, serde::Serialize};

/// One page's provenance.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Provenance {
    pub path: String,
    pub title: String,
    /// Its `checked:` property, as written.
    pub checked: Option<String>,
    /// Whether it links (or embeds) anything under `raw/`.
    pub sourced: bool,
}

impl Index {
    /// The pages under `folder`, by path, with their provenance.
    pub fn provenance(&self, folder: &str, limit: usize) -> Result<Vec<Provenance>, Error> {
        let prefix = format!("{}/%", super::query::like_escape(&folder.to_lowercase()));
        let mut statement = self.db.prepare_cached(
            "SELECT n.path, n.title,
                (SELECT p.value FROM props p WHERE p.note = n.id AND p.key = 'checked' LIMIT 1),
                EXISTS (SELECT 1 FROM links l LEFT JOIN notes d ON d.id = l.dst
                    WHERE l.note = n.id AND (d.path_key LIKE 'raw/%' OR l.target_key LIKE 'raw/%'
                        OR l.target_key LIKE '../raw/%'))
             FROM notes n WHERE n.path_key LIKE ?1 ESCAPE '\\' ORDER BY n.path_key LIMIT ?2",
        )?;
        let rows = statement.query_map(params![prefix, limit as i64], |row| {
            let checked: Option<String> = row.get(2)?;
            Ok(Provenance {
                path: row.get(0)?,
                title: row.get(1)?,
                // Stored as JSON: a date reads back quoted.
                checked: checked
                    .map(|value| value.trim_matches('"').to_string())
                    .filter(|value| !value.is_empty() && value != "null"),
                sourced: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

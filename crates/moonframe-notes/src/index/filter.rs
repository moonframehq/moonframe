//! Structured queries for agents: notes by `type:`, tag, property and
//! folder together, and the titles more than one note shares.

use {
    super::{Index, Listed, query::like_escape},
    crate::Error,
    rusqlite::params,
    serde::Serialize,
    std::collections::BTreeMap,
};

/// What [`Index::query`] matches: every field given must hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// `type:` value, case-insensitive.
    pub kind: Option<String>,
    /// A tag without `#`; `a` also matches `a/b`.
    pub tag: Option<String>,
    /// A frontmatter key the note has.
    pub property: Option<String>,
    /// With `property`, the value it holds (or one of the list it holds),
    /// compared case-insensitively.
    pub value: Option<String>,
    /// Only notes under this folder (`wiki`).
    pub folder: Option<String>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.kind.is_none()
            && self.tag.is_none()
            && self.property.is_none()
            && self.folder.is_none()
    }
}

/// A title more than one note has: links by that bare name are ambiguous.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Ambiguous {
    pub title: String,
    pub paths: Vec<String>,
}

impl Index {
    /// Notes matching every part of `filter`, newest change first.
    pub fn query(
        &self,
        filter: &Filter,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Listed>, Error> {
        let lower = |text: &Option<String>| {
            text.as_deref()
                .map(|text| text.trim().trim_start_matches('#').to_lowercase())
        };
        let kind = lower(&filter.kind);
        let tag = lower(&filter.tag);
        let tag_prefix = tag.as_deref().map(|tag| format!("{}/%", like_escape(tag)));
        let property = lower(&filter.property);
        let value = filter.value.as_deref().map(str::to_lowercase);
        // Property values are stored as JSON: a string with its quotes.
        let quoted = value
            .as_deref()
            .map(|value| serde_json::json!(value).to_string());
        let folder = lower(&filter.folder)
            .map(|folder| format!("{}/%", like_escape(folder.trim_end_matches('/'))));
        let mut statement = self.db.prepare_cached(
            "SELECT n.path, n.title, n.excerpt, n.sort_time, n.words FROM notes n
             WHERE (?1 IS NULL OR lower(n.kind) = ?1)
               AND (?2 IS NULL OR EXISTS (SELECT 1 FROM tags t WHERE t.note = n.id
                    AND (t.key = ?2 OR t.key LIKE ?3 ESCAPE '\\')))
               AND (?4 IS NULL OR EXISTS (SELECT 1 FROM props p WHERE p.note = n.id AND p.key = ?4
                    AND (?5 IS NULL OR lower(p.value) = ?5 OR lower(p.value) = ?6
                         OR (json_valid(p.value) AND json_type(p.value) = 'array'
                             AND EXISTS (SELECT 1 FROM json_each(p.value) e
                                         WHERE lower(CAST(e.value AS TEXT)) = ?5)))))
               AND (?7 IS NULL OR n.path_key LIKE ?7 ESCAPE '\\')
             ORDER BY n.sort_time DESC, n.path LIMIT ?8 OFFSET ?9",
        )?;
        let rows = statement.query_map(
            params![
                kind,
                tag,
                tag_prefix,
                property,
                value,
                quoted,
                folder,
                limit as i64,
                offset as i64
            ],
            |row| {
                Ok(Listed {
                    path: row.get(0)?,
                    title: row.get(1)?,
                    excerpt: row.get(2)?,
                    mtime: row.get(3)?,
                    words: row.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Titles (file names) more than one note has, daily notes aside: a
    /// bare `[[Title]]` link to one picks by folder, which may not be the
    /// note meant.
    pub fn ambiguous(&self, limit: usize) -> Result<Vec<Ambiguous>, Error> {
        let mut statement = self.db.prepare_cached(
            "SELECT n.title_key, n.path FROM notes n
             WHERE COALESCE(lower(n.kind), '') != 'day'
               AND n.title_key IN (SELECT title_key FROM notes GROUP BY title_key HAVING count(*) > 1)
             ORDER BY n.title_key, n.path",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut by_title: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in rows {
            let (key, path) = row?;
            by_title.entry(key).or_default().push(path);
        }
        Ok(by_title
            .into_values()
            .filter(|paths| paths.len() > 1)
            .take(limit)
            .map(|paths| Ambiguous {
                title: crate::text::stem(&paths[0]).to_string(),
                paths,
            })
            .collect())
    }
}

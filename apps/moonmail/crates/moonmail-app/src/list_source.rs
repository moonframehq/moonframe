use {
    chrono::{DateTime, FixedOffset, Local},
    moonframe::{Data, ListSource, SharedList},
    std::{
        collections::{BTreeMap, HashMap},
        sync::{
            Arc, RwLock,
            atomic::{AtomicBool, Ordering},
        },
    },
};

#[derive(Clone, Debug)]
pub struct MailMessageRow {
    pub id: u64,
    pub sender: Arc<str>,
    pub subject: Arc<str>,
    pub snippet: Option<Arc<str>>,
    pub recipients: Arc<str>,
    pub date: i64,
    pub unread: bool,
    pub starred: bool,
    pub attachments: bool,
    pub checked: bool,
    pub thread_count: u64,
    pub depth: u8,
    pub group: u64,
    pub branch: bool,
    pub expanded: bool,
    pub spamsieve_score: Option<Arc<str>>,
}

#[derive(Clone, Debug)]
pub enum MailListRow {
    Message(MailMessageRow),
    ThreadPager {
        id: u64,
        thread_more: bool,
        thread_cursor: u64,
    },
}

/// Zero-copy [`ListSource`] backing Moonmail's message and correspondence lists.
///
/// Reversing a flat sort flips [`Self::reversed`] on an [`Arc`]-shared row
/// buffer in O(1) without cloning any rows, and date formatting runs lazily
/// only for visible rows requested by Moonframe's `ui.list`.
#[derive(Clone, Debug)]
pub struct MailListSource {
    rows: Arc<Vec<MailListRow>>,
    unread_overrides: Arc<RwLock<HashMap<u64, bool>>>,
    has_unread_overrides: Arc<AtomicBool>,
    reversed: bool,
    revision: u64,
    now: DateTime<FixedOffset>,
}

impl MailListSource {
    pub fn empty() -> Self {
        Self {
            rows: Arc::new(Vec::new()),
            unread_overrides: Arc::new(RwLock::new(HashMap::new())),
            has_unread_overrides: Arc::new(AtomicBool::new(false)),
            reversed: false,
            revision: 0,
            now: Local::now().fixed_offset(),
        }
    }

    pub fn new(rows: Vec<MailListRow>, revision: u64) -> Self {
        Self {
            rows: Arc::new(rows),
            unread_overrides: Arc::new(RwLock::new(HashMap::new())),
            has_unread_overrides: Arc::new(AtomicBool::new(false)),
            reversed: false,
            revision,
            now: Local::now().fixed_offset(),
        }
    }

    /// Flip row order in O(1) by sharing the existing `Arc<Vec<MailListRow>>`.
    pub fn reversed_clone(&self, revision: u64) -> Self {
        Self {
            rows: Arc::clone(&self.rows),
            unread_overrides: Arc::clone(&self.unread_overrides),
            has_unread_overrides: Arc::clone(&self.has_unread_overrides),
            reversed: !self.reversed,
            revision,
            now: self.now,
        }
    }

    /// Patch one message's `unread` indicator in O(1) without cloning rows or
    /// copying previously recorded overrides.
    pub fn with_unread(&self, id: u64, unread: bool, revision: u64) -> Self {
        self.unread_overrides
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, unread);
        self.has_unread_overrides.store(true, Ordering::Release);
        Self {
            rows: Arc::clone(&self.rows),
            unread_overrides: Arc::clone(&self.unread_overrides),
            has_unread_overrides: Arc::clone(&self.has_unread_overrides),
            reversed: self.reversed,
            revision,
            now: self.now,
        }
    }

    fn effective_unread(&self, row: &MailMessageRow) -> bool {
        if !self.has_unread_overrides.load(Ordering::Acquire) {
            return row.unread;
        }
        self.unread_overrides
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&row.id)
            .copied()
            .unwrap_or(row.unread)
    }

    pub fn row_at(&self, index: usize) -> Option<&MailListRow> {
        let len = self.rows.len();
        if index >= len {
            return None;
        }
        let physical = if self.reversed {
            len - 1 - index
        } else {
            index
        };
        self.rows.get(physical)
    }

    pub fn shared(self: &Arc<Self>) -> SharedList {
        let source: Arc<dyn ListSource> = self.clone();
        SharedList::new(source)
    }
}

fn u64_to_data(value: u64) -> Data {
    i64::try_from(value).map_or_else(|_| Data::Number(value as f64), Data::Integer)
}

fn format_date_label(timestamp: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(timestamp)
        .ok()
        .and_then(|date| {
            date.format(&time::format_description::well_known::Rfc2822)
                .ok()
        })
        .unwrap_or_default()
}

fn format_date_data(timestamp: i64, now: DateTime<FixedOffset>) -> Data {
    let Some(fmt) = crate::date_format::format_local(timestamp, now) else {
        return Data::Nil;
    };
    let mut map = BTreeMap::new();
    map.insert("full".to_owned(), Data::String(fmt.full));
    map.insert("medium".to_owned(), Data::String(fmt.medium));
    map.insert("short".to_owned(), Data::String(fmt.short));
    map.insert("compact".to_owned(), Data::String(fmt.compact));
    map.insert("time".to_owned(), Data::String(fmt.time));
    if let Some(relative) = fmt.relative {
        map.insert("relative".to_owned(), Data::String(relative));
    }
    Data::Map(map)
}

impl ListSource for MailListSource {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn row_is_lazy(&self, _index: usize) -> bool {
        true
    }

    fn field(&self, index: usize, key: &str) -> Option<Data> {
        match self.row_at(index)? {
            MailListRow::Message(row) => match key {
                "id" => Some(u64_to_data(row.id)),
                "sender" => Some(Data::String(row.sender.as_ref().to_owned())),
                "subject" => Some(Data::String(row.subject.as_ref().to_owned())),
                "snippet" => row
                    .snippet
                    .as_deref()
                    .map(|snippet| Data::String(snippet.to_owned())),
                "recipients" => Some(Data::String(row.recipients.as_ref().to_owned())),
                "date" => Some(Data::Integer(row.date)),
                "date_label" => Some(Data::String(format_date_label(row.date))),
                "date_fmt" => Some(format_date_data(row.date, self.now)),
                "unread" => Some(Data::Bool(self.effective_unread(row))),
                "starred" => Some(Data::Bool(row.starred)),
                "attachments" => Some(Data::Bool(row.attachments)),
                "checked" => Some(Data::Bool(row.checked)),
                "thread_count" => Some(u64_to_data(row.thread_count)),
                "depth" => Some(Data::Integer(i64::from(row.depth))),
                "group" => Some(u64_to_data(row.group)),
                "branch" => Some(Data::Bool(row.branch)),
                "expanded" => Some(Data::Bool(row.expanded)),
                "spamsieve_score" => row
                    .spamsieve_score
                    .as_deref()
                    .map(|score| Data::String(score.to_owned())),
                "thread_pager" => Some(Data::Bool(false)),
                _ => None,
            },
            MailListRow::ThreadPager {
                id,
                thread_more,
                thread_cursor,
            } => match key {
                "id" => Some(u64_to_data(*id)),
                "thread_pager" => Some(Data::Bool(true)),
                "thread_more" => Some(Data::Bool(*thread_more)),
                "thread_cursor" => Some(u64_to_data(*thread_cursor)),
                "depth" => Some(Data::Integer(1)),
                _ => None,
            },
        }
    }

    fn get(&self, index: usize) -> Option<Data> {
        let mut map = BTreeMap::new();
        match self.row_at(index)? {
            MailListRow::Message(row) => {
                map.insert("id".to_owned(), u64_to_data(row.id));
                map.insert(
                    "sender".to_owned(),
                    Data::String(row.sender.as_ref().to_owned()),
                );
                map.insert(
                    "subject".to_owned(),
                    Data::String(row.subject.as_ref().to_owned()),
                );
                if let Some(snippet) = row.snippet.as_deref() {
                    map.insert("snippet".to_owned(), Data::String(snippet.to_owned()));
                }
                map.insert(
                    "recipients".to_owned(),
                    Data::String(row.recipients.as_ref().to_owned()),
                );
                map.insert("date".to_owned(), Data::Integer(row.date));
                map.insert(
                    "date_label".to_owned(),
                    Data::String(format_date_label(row.date)),
                );
                let date_fmt = format_date_data(row.date, self.now);
                if !matches!(date_fmt, Data::Nil) {
                    map.insert("date_fmt".to_owned(), date_fmt);
                }
                map.insert("unread".to_owned(), Data::Bool(self.effective_unread(row)));
                map.insert("starred".to_owned(), Data::Bool(row.starred));
                map.insert("attachments".to_owned(), Data::Bool(row.attachments));
                map.insert("checked".to_owned(), Data::Bool(row.checked));
                map.insert("thread_count".to_owned(), u64_to_data(row.thread_count));
                map.insert("depth".to_owned(), Data::Integer(i64::from(row.depth)));
                map.insert("group".to_owned(), u64_to_data(row.group));
                map.insert("branch".to_owned(), Data::Bool(row.branch));
                map.insert("expanded".to_owned(), Data::Bool(row.expanded));
                if let Some(score) = row.spamsieve_score.as_deref() {
                    map.insert("spamsieve_score".to_owned(), Data::String(score.to_owned()));
                }
            },
            MailListRow::ThreadPager {
                id,
                thread_more,
                thread_cursor,
            } => {
                map.insert("id".to_owned(), u64_to_data(*id));
                map.insert("thread_pager".to_owned(), Data::Bool(true));
                map.insert("thread_more".to_owned(), Data::Bool(*thread_more));
                map.insert("thread_cursor".to_owned(), u64_to_data(*thread_cursor));
                map.insert("depth".to_owned(), Data::Integer(1));
            },
        }
        Some(Data::Map(map))
    }
}

/// Convert a metadata [`serde_json::Value`] tree directly into [`moonframe::Data`]
/// so [`Data::VirtualList`] handles can be attached without round-tripping rows
/// through JSON.
pub fn json_to_data(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(flag) => Data::Bool(*flag),
        serde_json::Value::Number(number) => number
            .as_i64()
            .map(Data::Integer)
            .or_else(|| number.as_u64().map(u64_to_data))
            .or_else(|| number.as_f64().map(Data::Number))
            .unwrap_or(Data::Nil),
        serde_json::Value::String(text) => Data::String(text.clone()),
        serde_json::Value::Array(items) => Data::List(items.iter().map(json_to_data).collect()),
        serde_json::Value::Object(entries) => Data::Map(
            entries
                .iter()
                .map(|(key, item)| (key.clone(), json_to_data(item)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message_row(id: u64, unread: bool) -> MailListRow {
        MailListRow::Message(MailMessageRow {
            id,
            sender: Arc::from("sender@example.org"),
            subject: Arc::from(format!("Subject {id}")),
            snippet: None,
            recipients: Arc::from("you@example.org"),
            date: id as i64,
            unread,
            starred: false,
            attachments: false,
            checked: false,
            thread_count: 1,
            depth: 0,
            group: id,
            branch: false,
            expanded: false,
            spamsieve_score: None,
        })
    }

    #[test]
    fn with_unread_shares_backing_buffers_without_cloning_and_bumps_revision() {
        let rows: Vec<_> = (1..=100).map(|id| message_row(id, true)).collect();
        let initial = Arc::new(MailListSource::new(rows, 1));
        let initial_shared = initial.shared();
        let mut current = Arc::clone(&initial);

        for id in 1..=100 {
            let next = Arc::new(current.with_unread(id, false, id + 1));
            assert!(
                Arc::ptr_eq(&initial.rows, &next.rows),
                "rows buffer must stay shared"
            );
            assert!(
                Arc::ptr_eq(&initial.unread_overrides, &next.unread_overrides),
                "unread override map must stay shared without per-click cloning"
            );
            assert_ne!(current.shared(), next.shared());
            current = next;
        }

        assert_ne!(initial_shared, current.shared());
        for idx in 0..100 {
            assert_eq!(current.field(idx, "unread"), Some(Data::Bool(false)));
        }

        // Reversed clones share overrides and reflect subsequent O(1) patches.
        let reversed = Arc::new(current.reversed_clone(200));
        let patched = Arc::new(reversed.with_unread(1, true, 201));
        assert!(Arc::ptr_eq(
            &initial.unread_overrides,
            &patched.unread_overrides
        ));
        // Row id=1 sits at the end when reversed.
        assert_eq!(patched.field(99, "id"), Some(Data::Integer(1)));
        assert_eq!(patched.field(99, "unread"), Some(Data::Bool(true)));
        assert_eq!(patched.field(0, "id"), Some(Data::Integer(100)));
        assert_eq!(patched.field(0, "unread"), Some(Data::Bool(false)));
    }
}

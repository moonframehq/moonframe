use {
    crate::{Archive, Error, Result},
    rusqlite::params,
    serde::Serialize,
};

/// Entries kept; older ones are dropped as new ones arrive.
const KEEP: i64 = 1000;

/// One agent tool call made by a client outside the app.
#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    pub id: i64,
    /// Unix seconds.
    pub at: i64,
    /// Who made it: `cli` or `mcp`.
    pub source: String,
    /// The tool called.
    pub tool: String,
    /// It may change mail or the app, as opposed to only looking.
    pub writes: bool,
    /// It succeeded; otherwise `summary` says why not.
    pub ok: bool,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub reversible: bool,
    pub undone: bool,
}

/// A call to log.
pub struct Call<'a> {
    pub source: &'a str,
    pub tool: &'a str,
    pub writes: bool,
    pub ok: bool,
    pub summary: &'a str,
}

impl Archive {
    /// Changes when another connection commits, and never for this one's own
    /// writes, so a reader can poll it cheaply to notice outside changes.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self
            .connection
            .pragma_query_value(None, "data_version", |row| row.get(0))?)
    }

    /// Logged after the change it describes commits: an audit trail for the
    /// user, not part of the change's own atomicity.
    pub fn record_activity(&self, call: &Call<'_>) -> Result<i64> {
        self.record_activity_for(call, None)
    }

    /// Log an activity entry tagged with the exact non-colliding `agent_id`.
    pub fn record_activity_for(&self, call: &Call<'_>, agent_id: Option<&str>) -> Result<i64> {
        insert_activity_in_tx(&self.connection, call, agent_id)
    }

    /// Atomically commit an activity row AND its linked `act_*` action record
    /// in ONE SQLite transaction so the open window can never observe an
    /// activity entry before its Undo metadata is present.
    pub fn record_activity_and_action(
        &mut self,
        call: &Call<'_>,
        agent_id: Option<&str>,
        account: &str,
        undo_payload: Option<&str>,
    ) -> Result<(i64, String)> {
        let tx = self.connection.transaction()?;
        let activity_id = insert_activity_in_tx(&tx, call, agent_id)?;
        let action_id = crate::agents::insert_agent_action_in_tx(
            &tx,
            activity_id,
            agent_id,
            call.tool,
            account,
            undo_payload,
        )?;
        tx.commit()?;
        Ok((activity_id, action_id))
    }

    /// Entries after `after`, oldest first, at most `limit`.
    pub fn activity_after(&self, after: i64, limit: usize) -> Result<Vec<Activity>> {
        let mut query = self.connection.prepare(
            "SELECT a.id,a.at,a.source,a.tool,a.writes,a.ok,a.summary,
                    aa.action_id,COALESCE(a.agent_id,aa.agent_id),COALESCE(aa.reversible,0),aa.undone_at IS NOT NULL
             FROM activity a
             LEFT JOIN agent_actions aa ON aa.activity_id=a.id
             WHERE a.id>?1 ORDER BY a.id LIMIT ?2",
        )?;
        Ok(query
            .query_map(params![after, limit.min(1000) as i64], decode_activity)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Entries strictly owned by `agent_id`, filtered in SQL before `LIMIT`.
    pub fn activity_after_for_agent(
        &self,
        agent_id: &str,
        after: i64,
        limit: usize,
    ) -> Result<Vec<Activity>> {
        let mut query = self.connection.prepare(
            "SELECT a.id,a.at,a.source,a.tool,a.writes,a.ok,a.summary,
                    aa.action_id,COALESCE(a.agent_id,aa.agent_id),COALESCE(aa.reversible,0),aa.undone_at IS NOT NULL
             FROM activity a
             LEFT JOIN agent_actions aa ON aa.activity_id=a.id
             WHERE a.id>?1 AND COALESCE(a.agent_id,aa.agent_id)=?2 ORDER BY a.id LIMIT ?3",
        )?;
        Ok(query
            .query_map(
                params![after, agent_id, limit.min(1000) as i64],
                decode_activity,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The newest entry's ID, or zero.
    pub fn latest_activity(&self) -> Result<i64> {
        Ok(self
            .connection
            .query_row("SELECT COALESCE(MAX(id),0) FROM activity", [], |row| {
                row.get(0)
            })?)
    }
}

fn insert_activity_in_tx(
    conn: &rusqlite::Connection,
    call: &Call<'_>,
    agent_id: Option<&str>,
) -> Result<i64> {
    if call.source.is_empty() || call.source.len() > 32 || call.tool.len() > 64 {
        return Err(Error::Invalid("Invalid activity entry"));
    }
    // A long summary (an error chain) is cut, not refused: the log keeps every call.
    let mut end = call.summary.len().min(500);
    while !call.summary.is_char_boundary(end) {
        end -= 1;
    }
    conn.execute(
        "INSERT INTO activity(at,source,agent_id,tool,writes,ok,summary) VALUES (unixepoch(),?1,?2,?3,?4,?5,?6)",
        params![
            call.source,
            agent_id,
            call.tool,
            call.writes,
            call.ok,
            &call.summary[..end]
        ],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute("DELETE FROM activity WHERE id<=?1", [id - KEEP])?;
    Ok(id)
}

fn decode_activity(row: &rusqlite::Row<'_>) -> rusqlite::Result<Activity> {
    Ok(Activity {
        id: row.get(0)?,
        at: row.get(1)?,
        source: row.get(2)?,
        tool: row.get(3)?,
        writes: row.get(4)?,
        ok: row.get(5)?,
        summary: row.get(6)?,
        action_id: row.get(7)?,
        agent_id: row.get(8)?,
        reversible: row.get::<_, i64>(9)? != 0,
        undone: row.get::<_, i64>(10)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call<'a>(source: &'a str, summary: &'a str) -> Call<'a> {
        Call {
            source,
            tool: "set_keyword",
            writes: true,
            ok: true,
            summary,
        }
    }

    #[test]
    fn data_version_moves_only_for_other_connections_and_activity_pages() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let app = Archive::open(dir.path())?;
        let before = app.data_version()?;
        app.record_activity(&call("cli", "own write"))?;
        assert_eq!(
            app.data_version()?,
            before,
            "own commits are not outside changes"
        );
        let agent = Archive::open(dir.path())?;
        agent.record_activity(&call("mcp", "Tagged 2 messages"))?;
        assert_ne!(app.data_version()?, before);
        let entries = app.activity_after(1, 10)?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].summary, "Tagged 2 messages");
        assert_eq!(app.latest_activity()?, entries[0].id);
        assert!(app.record_activity(&call("", "x")).is_err());
        Ok(())
    }
}

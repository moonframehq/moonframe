//! Deleting for good what no folder holds any more. Moonmail itself keeps
//! such messages; a copy that must follow its server calls this.

use {
    crate::{Archive, Result, reply_zero, thread_graph},
    moonmail_core::MessageId,
    rusqlite::{OptionalExtension, params},
};

/// A message in no folder, whose content is still here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GoneMessage {
    pub id: MessageId,
    pub blob: String,
}

impl Archive {
    /// From here on, what this connection deletes or moves is overwritten,
    /// rather than left in the file until its place is used again. For each
    /// one that writes to an archive that is purged.
    pub fn delete_securely(&self) -> Result<()> {
        self.connection.pragma_update(None, "secure_delete", "ON")?;
        Ok(())
    }

    /// Messages in no folder, the oldest first. Ask between two syncs: during
    /// one, a message that changes its place may be in none for a moment.
    pub fn gone_messages(&self, limit: usize) -> Result<Vec<GoneMessage>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id,blob FROM messages m WHERE blob<>''
             AND NOT EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id)
             ORDER BY id LIMIT ?1",
        )?;
        let rows = statement.query_map([limit.min(500) as i64], |row| {
            Ok(GoneMessage {
                id: MessageId(row.get::<_, i64>(0)? as u64),
                blob: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a message that a folder holds has this original.
    pub fn blob_in_use(&self, blob: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m WHERE m.blob=?1
             AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id))",
            [blob],
            |row| row.get(0),
        )?)
    }

    /// Deletes what the messages say, and who wrote them to whom; one that a
    /// folder holds stays. Its search entry and original are the caller's to
    /// delete first: an interrupted purge then finds the message again.
    ///
    /// The bare row stays, so its number never names another message, tied to
    /// nothing on the server: the same mail put back there is new here.
    pub fn purge_messages(&mut self, ids: &[MessageId]) -> Result<()> {
        let tx = self.connection.transaction()?;
        for id in ids {
            let id = id.0 as i64;
            let account = tx
                .query_row(
                    "SELECT account FROM messages m WHERE id=?1
                     AND NOT EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id)",
                    [id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            let Some(account) = account else {
                continue;
            };
            let linked = tx
                .prepare_cached(
                    "SELECT n.id FROM thread_edges e JOIN thread_nodes n ON n.id IN (e.a,e.b)
                     WHERE e.source=?1 AND n.kind='rfc' GROUP BY n.id",
                )?
                .query_map([id], |row| row.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for table in [
                // keep-sorted start
                "addresses",
                "bodies",
                "changes",
                "message_lists",
                "message_unsubscribe",
                // keep-sorted end
            ] {
                tx.execute(&format!("DELETE FROM {table} WHERE message_id=?1"), [id])?;
            }
            // It names who waits for an answer. What is left of the
            // conversation is looked at anew.
            if tx.execute("DELETE FROM reply_threads WHERE last_message_id=?1", [id])? > 0 {
                reply_zero::mark_account_dirty_on(&tx, &account)?;
            }
            // Lists that are empty, not missing: nothing is looked for in the
            // original to fill them.
            tx.execute(
                "UPDATE messages SET origin=?2,thread_key=?2,blob='',subject='',sender='',
                 address='',recipients='',snippet='',date=0,header_date=NULL,received_at=NULL,
                 rfc_id=NULL,references_json='[]',in_reply_to=NULL,reply_addresses_json='[]',
                 gm_msgid=NULL,gm_thrid=NULL,gmail_labels=NULL,attachments=0 WHERE id=?1",
                params![id, format!("purged:{id}")],
            )?;
            // It ties no conversation together any more, and the Message-IDs
            // that it alone named go.
            thread_graph::update(&tx, id)?;
            for node in linked {
                tx.execute(
                    "DELETE FROM thread_nodes WHERE id=?1
                     AND NOT EXISTS(SELECT 1 FROM thread_edges WHERE a=?1 OR b=?1)",
                    [node],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// How many messages a folder holds.
    pub fn live_total(&self) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT COUNT(DISTINCT message_id) FROM occurrences",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64)
    }
}

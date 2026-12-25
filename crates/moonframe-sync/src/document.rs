use {
    crate::Error,
    loro::{ExportMode, LoroDoc, PeerID, VersionVector},
};

/// How much a document may hold, so a guest can't grow the owner's disk or
/// memory without end. Checked before an update is merged, never after.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The largest update or snapshot accepted, in bytes.
    pub update_bytes: usize,
    /// The most operations a document's history may hold.
    pub ops: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            update_bytes: 4 << 20,
            ops: 2_000_000,
        }
    }
}

/// One shared document: a Loro document with limits on what it takes in.
///
/// Edit it through [`Document::loro`] and [`Document::commit`]; send what
/// changed with [`Document::updates_since`]; take in another copy's changes
/// with [`Document::apply`].
pub struct Document {
    doc: LoroDoc,
    limits: Limits,
}

impl Document {
    /// A new, empty document written to as `peer`, which must be unique to
    /// this copy and never reused: two copies writing as one peer corrupt
    /// each other's history.
    pub fn new(peer: PeerID, limits: Limits) -> Result<Self, Error> {
        let doc = LoroDoc::new();
        doc.set_peer_id(peer)
            .map_err(|error| Error::Decode(error.to_string()))?;
        Ok(Self { doc, limits })
    }

    /// A document read back from its own [`Document::snapshot`], written to
    /// as `peer`. Neither limit applies: the file is this app's own, and a
    /// document it kept must open again, whatever it grew to.
    pub fn open(peer: PeerID, snapshot: &[u8], limits: Limits) -> Result<Self, Error> {
        let document = Self::new(peer, limits)?;
        document.merge(snapshot, usize::MAX, usize::MAX)?;
        Ok(document)
    }

    /// The document itself, to read and edit. Edits are sent once committed.
    pub fn loro(&self) -> &LoroDoc {
        &self.doc
    }

    /// Ends the current change, so it can be sent and undone as one.
    pub fn commit(&self) {
        self.doc.commit();
    }

    /// What this copy has seen, to ask another copy for the rest.
    pub fn version(&self) -> VersionVector {
        self.doc.oplog_vv()
    }

    /// The operations in the document's history.
    pub fn len_ops(&self) -> usize {
        self.doc.len_ops()
    }

    /// The whole document, history included, to save or to send a newcomer.
    pub fn snapshot(&self) -> Result<Vec<u8>, Error> {
        self.doc
            .export(ExportMode::Snapshot)
            .map_err(|error| Error::Encode(error.to_string()))
    }

    /// What this copy has that one at `version` lacks.
    pub fn updates_since(&self, version: &VersionVector) -> Result<Vec<u8>, Error> {
        self.doc
            .export(ExportMode::updates(version))
            .map_err(|error| Error::Encode(error.to_string()))
    }

    /// Merges another copy's update or snapshot. Refused whole, before any of
    /// it is merged, when it is too large, does not decode, or would take the
    /// history over the limit. Returns whether the document changed.
    pub fn apply(&self, bytes: &[u8]) -> Result<bool, Error> {
        self.merge(bytes, self.limits.update_bytes, self.limits.ops)
    }

    /// Whether a local edit of `ops` more operations fits the limit: checked
    /// before the edit, so a refused one changes nothing.
    pub fn room(&self, ops: usize) -> Result<(), Error> {
        let total = self.doc.len_ops().saturating_add(ops);
        if total > self.limits.ops {
            return Err(Error::TooManyOps {
                ops: total,
                limit: self.limits.ops,
            });
        }
        Ok(())
    }

    fn merge(&self, bytes: &[u8], byte_limit: usize, op_limit: usize) -> Result<bool, Error> {
        if bytes.len() > byte_limit {
            return Err(Error::TooLarge {
                size: bytes.len(),
                limit: byte_limit,
            });
        }
        let meta = LoroDoc::decode_import_blob_meta(bytes, true)
            .map_err(|error| Error::Decode(error.to_string()))?;
        // Counters count operations: what the blob holds past what this copy
        // has already is the most it can add.
        let known = self.doc.oplog_vv();
        let incoming: usize = meta
            .partial_end_vv
            .iter()
            .map(|(peer, end)| {
                let start = meta.partial_start_vv.get(peer).copied().unwrap_or(0);
                let have = known.get(peer).copied().unwrap_or(0);
                usize::try_from(end - start.max(have)).unwrap_or(0)
            })
            .sum();
        let ops = self.doc.len_ops().saturating_add(incoming);
        if ops > op_limit {
            return Err(Error::TooManyOps {
                ops,
                limit: op_limit,
            });
        }
        let before = self.doc.oplog_vv();
        self.doc
            .import(bytes)
            .map_err(|error| Error::Decode(error.to_string()))?;
        Ok(self.doc.oplog_vv() != before)
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, Limits};

    #[test]
    fn concurrent_edits_merge_the_same_on_both_sides() -> Result<(), crate::Error> {
        let a = Document::new(1, Limits::default())?;
        let b = Document::new(2, Limits::default())?;
        let stops = a.loro().get_movable_list("stops");
        for stop in ["Lisbon", "Seville", "Granada"] {
            stops
                .push(stop)
                .map_err(|e| crate::Error::Encode(e.to_string()))?;
        }
        a.commit();
        b.apply(&a.snapshot()?)?;

        // Both move and edit at once, without seeing each other.
        let (va, vb) = (a.version(), b.version());
        a.loro()
            .get_movable_list("stops")
            .mov(2, 0)
            .map_err(|e| crate::Error::Encode(e.to_string()))?;
        a.commit();
        let b_stops = b.loro().get_movable_list("stops");
        b_stops
            .mov(2, 1)
            .map_err(|e| crate::Error::Encode(e.to_string()))?;
        b_stops
            .push("Cordoba")
            .map_err(|e| crate::Error::Encode(e.to_string()))?;
        b.commit();

        b.apply(&a.updates_since(&vb)?)?;
        a.apply(&b.updates_since(&va)?)?;
        assert_eq!(a.loro().get_deep_value(), b.loro().get_deep_value());
        // A concurrent move never duplicates an item, as delete and insert would.
        assert_eq!(a.loro().get_movable_list("stops").len(), 4);
        Ok(())
    }

    #[test]
    fn refuses_what_is_over_the_limits_before_merging() -> Result<(), crate::Error> {
        let a = Document::new(1, Limits::default())?;
        let list = a.loro().get_list("items");
        for i in 0..100 {
            list.push(i)
                .map_err(|e| crate::Error::Encode(e.to_string()))?;
        }
        a.commit();
        let update = a.snapshot()?;

        let small = Limits {
            update_bytes: 1 << 20,
            ops: 50,
        };
        let b = Document::new(2, small)?;
        assert!(matches!(
            b.apply(&update),
            Err(crate::Error::TooManyOps { .. })
        ));
        assert_eq!(b.len_ops(), 0);

        // What a copy has already does not count again.
        let roomy = Limits {
            update_bytes: 1 << 20,
            ops: 150,
        };
        let d = Document::new(5, roomy)?;
        assert!(d.apply(&update)?);
        assert!(!d.apply(&update)?);
        assert!(d.room(50).is_ok() && d.room(51).is_err());

        let tiny = Limits {
            update_bytes: 8,
            ops: 1000,
        };
        let c = Document::new(3, tiny)?;
        assert!(matches!(
            c.apply(&update),
            Err(crate::Error::TooLarge { .. })
        ));
        assert!(matches!(
            Document::new(4, Limits::default())?.apply(b"not loro"),
            Err(crate::Error::Decode(_))
        ));
        Ok(())
    }
}

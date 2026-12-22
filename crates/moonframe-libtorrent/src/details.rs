//! What the details pane shows of one torrent beyond its status: each
//! peer in full, and the torrent's pieces, creator and hashes.

/// A connected peer, as qBittorrent's `sync/torrentPeers` tells one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeerDetail {
    pub ip: String,
    pub port: u16,
    pub client: String,
    /// qBittorrent's letters, in its order: `D d U u K ? O S I E e H X L P`.
    pub flags: String,
    /// `BT`, `μTP` or `Web`.
    pub connection: String,
    /// `RC4`, `Header` (obfuscated handshake only), or empty: plain.
    pub encryption: String,
    /// 0 to 1.
    pub progress: f32,
    /// Of the pieces we lack, the share this peer has (0 to 1).
    pub relevance: f32,
    /// Bytes a second, and in all, from it and to it.
    pub down: i32,
    pub up: i32,
    pub downloaded: i64,
    pub uploaded: i64,
}

/// A torrent's pieces, creator and hashes; `found` is false for none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TorrentDetail {
    pub found: bool,
    /// 0 until the metadata has come.
    pub pieces: i32,
    pub piece_size: i32,
    pub pieces_have: i32,
    pub created_by: String,
    pub comment: String,
    /// Unix seconds; 0 when the torrent does not say.
    pub created: i64,
    /// Bytes thrown away: failed hash checks and redundant blocks.
    pub wasted: i64,
    pub connections: i32,
    /// Negative or huge: no limit.
    pub connections_limit: i32,
    pub active_seconds: i64,
    /// Distributed copies among the connected peers; -1 when unknown.
    pub availability: f32,
    /// When a whole copy was last seen among the peers, Unix seconds.
    pub last_complete: i64,
    /// Hex; empty for a v2-only (or v1-only) torrent.
    pub info_hash_v1: String,
    pub info_hash_v2: String,
}

/// A piece's state in [`crate::Engine::piece_states`].
pub mod piece {
    pub const MISSING: u8 = 0;
    pub const DOWNLOADING: u8 = 1;
    pub const HAVE: u8 = 2;
}

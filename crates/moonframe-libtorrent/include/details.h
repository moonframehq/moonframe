// What the details pane reads and changes on one torrent: its peers in
// full, its pieces, its web seeds, and the session's banned addresses (see
// src/details.rs and src/details_bridge.rs for the Rust side).
#pragma once

#include "moonframe-libtorrent/include/shim.h"

namespace riptide {

struct PeerDetail;
struct TorrentDetail;

rust::Vec<PeerDetail> peer_details(Session const& session, rust::Str hash);
TorrentDetail torrent_details(Session const& session, rust::Str hash);
// 0 missing, 1 downloading, 2 had, one per piece.
rust::Vec<uint8_t> piece_states(Session const& session, rust::Str hash);
// How many connected peers have each piece.
rust::Vec<int32_t> piece_availability(Session const& session, rust::Str hash);
rust::Vec<rust::String> web_seeds(Session const& session, rust::Str hash);
// Refused for private torrents, as their peers come from the tracker alone.
bool add_web_seed(Session& session, rust::Str hash, rust::Str url);
bool remove_web_seed(Session& session, rust::Str hash, rust::Str url);
// Refused for private torrents: their peers come from the tracker alone.
bool connect_peer(Session& session, rust::Str hash, rust::Str ip, uint16_t port);
// Replaces the session's IP filter: these addresses blocked, all else let in.
void set_banned(Session& session, rust::Vec<rust::String> const& addresses);

} // namespace riptide

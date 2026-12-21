// The details pane's calls (include/details.h): read one torrent's peers,
// pieces and web seeds, change its web seeds, connect a peer, and ban
// addresses. Every call is short; libtorrent does the network work.

#include "moonframe-libtorrent/include/details.h"
#include "moonframe-libtorrent/src/details_bridge.rs.h"

#include <chrono>

#include <libtorrent/address.hpp>
#include <libtorrent/ip_filter.hpp>
#include <libtorrent/peer_info.hpp>
#include <libtorrent/torrent_info.hpp>
#include <libtorrent/torrent_status.hpp>

namespace riptide {

namespace {

template <typename Digest> std::string hex(Digest const& digest) {
    static char const digits[] = "0123456789abcdef";
    std::string out;
    for (auto byte : digest) {
        auto b = static_cast<unsigned char>(byte);
        out += digits[b >> 4];
        out += digits[b & 15];
    }
    return out;
}

// qBittorrent's peer flags, in its order: D d U u K ? O S I E e H X L P.
std::string flags(lt::peer_info const& p) {
    std::string out;
    bool interesting = bool(p.flags & lt::peer_info::interesting);
    bool choked = bool(p.flags & lt::peer_info::choked);
    bool remote_interested = bool(p.flags & lt::peer_info::remote_interested);
    bool remote_choked = bool(p.flags & lt::peer_info::remote_choked);
    if (interesting) out += remote_choked ? "d" : "D";
    if (remote_interested) out += choked ? "u" : "U";
    if (!remote_choked && !interesting) out += "K";
    if (!choked && !remote_interested) out += "?";
    if (p.flags & lt::peer_info::optimistic_unchoke) out += "O";
    if (p.flags & lt::peer_info::snubbed) out += "S";
    if (!(p.flags & lt::peer_info::local_connection)) out += "I";
    if (p.flags & lt::peer_info::rc4_encrypted) out += "E";
    else if (p.flags & lt::peer_info::plaintext_encrypted) out += "e";
    if (p.source & lt::peer_info::dht) out += "H";
    if (p.source & lt::peer_info::pex) out += "X";
    if (p.source & lt::peer_info::lsd) out += "L";
    if (p.flags & lt::peer_info::utp_socket) out += "P";
    return out;
}

} // namespace

rust::Vec<PeerDetail> peer_details(Session const& session, rust::Str hash) {
    rust::Vec<PeerDetail> out;
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return out;
    std::vector<lt::peer_info> list;
    h.get_peer_info(list);
    // Relevance as qBittorrent counts it: of the pieces we lack, the share
    // this peer has. Nothing to offer once we have them all.
    lt::torrent_status st = h.status(lt::torrent_handle::query_pieces);
    std::vector<int> missing;
    for (int i = 0; i < st.pieces.size(); ++i)
        if (!st.pieces.get_bit(lt::piece_index_t(i))) missing.push_back(i);
    for (auto const& p : list) {
        PeerDetail r;
        r.ip = p.ip.address().to_string();
        r.port = p.ip.port();
        r.client = p.client;
        r.flags = flags(p);
        if (p.connection_type == lt::peer_info::web_seed || p.connection_type == lt::peer_info::http_seed)
            r.connection = "Web";
        else
            r.connection = (p.flags & lt::peer_info::utp_socket) ? "μTP" : "BT";
        if (p.flags & lt::peer_info::rc4_encrypted) r.encryption = "RC4";
        else if (p.flags & lt::peer_info::plaintext_encrypted) r.encryption = "Header";
        r.progress = p.progress;
        r.relevance = 0;
        if (!missing.empty() && p.pieces.size() > 0) {
            int has = 0;
            for (int i : missing)
                if (i < p.pieces.size() && p.pieces.get_bit(lt::piece_index_t(i))) ++has;
            r.relevance = float(has) / float(missing.size());
        }
        r.down = p.payload_down_speed;
        r.up = p.payload_up_speed;
        r.downloaded = p.total_download;
        r.uploaded = p.total_upload;
        out.push_back(std::move(r));
    }
    return out;
}

TorrentDetail torrent_details(Session const& session, rust::Str hash) {
    TorrentDetail d{};
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return d;
    lt::torrent_status st = h.status();
    d.found = true;
    d.pieces_have = st.num_pieces;
    d.wasted = st.total_failed_bytes + st.total_redundant_bytes;
    d.connections = st.num_connections;
    d.connections_limit = st.connections_limit;
    d.active_seconds = std::chrono::duration_cast<std::chrono::seconds>(st.active_duration).count();
    d.availability = st.distributed_copies;
    d.last_complete = st.last_seen_complete;
    if (st.info_hashes.has_v1()) d.info_hash_v1 = hex(st.info_hashes.v1);
    if (st.info_hashes.has_v2()) d.info_hash_v2 = hex(st.info_hashes.v2);
    if (auto info = h.torrent_file()) {
        d.pieces = info->num_pieces();
        d.piece_size = info->piece_length();
        d.created_by = info->creator();
        d.comment = info->comment();
        d.created = info->creation_date();
    }
    return d;
}

rust::Vec<uint8_t> piece_states(Session const& session, rust::Str hash) {
    rust::Vec<uint8_t> out;
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return out;
    lt::torrent_status st = h.status(lt::torrent_handle::query_pieces);
    std::vector<uint8_t> states(std::size_t(st.pieces.size()), 0);
    for (int i = 0; i < st.pieces.size(); ++i)
        if (st.pieces.get_bit(lt::piece_index_t(i))) states[std::size_t(i)] = 2;
    std::vector<lt::partial_piece_info> queue;
    h.get_download_queue(queue);
    for (auto const& piece : queue) {
        auto i = std::size_t(static_cast<int>(piece.piece_index));
        if (i < states.size() && states[i] == 0) states[i] = 1;
    }
    out.reserve(states.size());
    for (auto s : states) out.push_back(s);
    return out;
}

rust::Vec<int32_t> piece_availability(Session const& session, rust::Str hash) {
    rust::Vec<int32_t> out;
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return out;
    std::vector<int> counts;
    h.piece_availability(counts);
    out.reserve(counts.size());
    for (int c : counts) out.push_back(c);
    return out;
}

rust::Vec<rust::String> web_seeds(Session const& session, rust::Str hash) {
    rust::Vec<rust::String> out;
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return out;
    for (auto const& url : h.url_seeds()) out.push_back(rust::String(url));
    return out;
}

bool add_web_seed(Session& session, rust::Str hash, rust::Str url) {
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return false;
    auto info = h.torrent_file();
    if (info && info->priv()) return false;
    h.add_url_seed(std::string(url));
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool remove_web_seed(Session& session, rust::Str hash, rust::Str url) {
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return false;
    h.remove_url_seed(std::string(url));
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool connect_peer(Session& session, rust::Str hash, rust::Str ip, uint16_t port) {
    lt::torrent_handle h = session.handle(hash);
    if (!h.is_valid()) return false;
    auto info = h.torrent_file();
    if (info && info->priv()) return false;
    lt::error_code ec;
    lt::address address = lt::make_address(std::string(ip), ec);
    if (ec || port == 0) return false;
    h.connect_peer(lt::tcp::endpoint(address, port));
    return true;
}

void set_banned(Session& session, rust::Vec<rust::String> const& addresses) {
    lt::ip_filter filter;
    for (auto const& text : addresses) {
        lt::error_code ec;
        lt::address address = lt::make_address(std::string(text), ec);
        if (!ec) filter.add_rule(address, address, lt::ip_filter::blocked);
    }
    session.lt_session().set_ip_filter(std::move(filter));
}

} // namespace riptide

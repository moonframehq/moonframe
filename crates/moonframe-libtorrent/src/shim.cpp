// Riptide's bridge to libtorrent-rasterbar 2.x. Every call is short and
// returns plain data; libtorrent's own threads do the network and disk work.

#include "moonframe-libtorrent/include/shim.h"
#include "moonframe-libtorrent/src/bridge.rs.h"

#include <algorithm>
#include <chrono>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <sstream>
#include <unordered_map>
#include <utility>

#include <libtorrent/add_torrent_params.hpp>
#include <libtorrent/alert_types.hpp>
#include <libtorrent/announce_entry.hpp>
#include <libtorrent/error_code.hpp>
#include <libtorrent/ip_filter.hpp>
#include <libtorrent/magnet_uri.hpp>
#include <libtorrent/peer_info.hpp>
#include <libtorrent/read_resume_data.hpp>
#include <libtorrent/session_params.hpp>
#include <libtorrent/session_stats.hpp>
#include <libtorrent/settings_pack.hpp>
#include <libtorrent/torrent_info.hpp>
#include <libtorrent/torrent_status.hpp>
#include <libtorrent/version.hpp>
#include <libtorrent/write_resume_data.hpp>

namespace fs = std::filesystem;

namespace riptide {

namespace {

lt::settings_pack pack(Settings const& s) {
    lt::settings_pack p;
    p.set_str(lt::settings_pack::listen_interfaces, std::string(s.listen_interfaces));
    p.set_str(lt::settings_pack::outgoing_interfaces, std::string(s.outgoing_interfaces));
    p.set_str(lt::settings_pack::peer_fingerprint, std::string(s.fingerprint));
    p.set_str(lt::settings_pack::user_agent, std::string(s.user_agent));
    p.set_bool(lt::settings_pack::enable_dht, s.dht);
    p.set_bool(lt::settings_pack::enable_lsd, s.lsd);
    p.set_bool(lt::settings_pack::enable_upnp, s.upnp);
    p.set_bool(lt::settings_pack::enable_natpmp, s.natpmp);
    // What private trackers expect of a well-behaved client.
    p.set_bool(lt::settings_pack::announce_to_all_tiers, true);
    p.set_bool(lt::settings_pack::announce_to_all_trackers, true);
    p.set_bool(lt::settings_pack::anonymous_mode, false);
    queue_settings(p, s.queue);
    p.set_int(lt::settings_pack::download_rate_limit, s.download_limit);
    p.set_int(lt::settings_pack::upload_rate_limit, s.upload_limit);
    // A SOCKS5 proxy (a WireGuard tunnel in user space, a VPN's proxy):
    // peers, trackers and DHT all go through it, and fail rather than go
    // around it when it is down.
    std::string proxy(s.proxy_host);
    if (!proxy.empty()) {
        p.set_int(lt::settings_pack::proxy_type, lt::settings_pack::socks5);
        p.set_str(lt::settings_pack::proxy_hostname, proxy);
        p.set_int(lt::settings_pack::proxy_port, int(s.proxy_port));
        p.set_bool(lt::settings_pack::proxy_peer_connections, true);
        p.set_bool(lt::settings_pack::proxy_tracker_connections, true);
        p.set_bool(lt::settings_pack::proxy_hostnames, true);
    } else {
        p.set_int(lt::settings_pack::proxy_type, lt::settings_pack::none);
    }
    // The settings window's choices, by name: connection limits, uTP and
    // TCP, encryption. A name this libtorrent does not know is skipped.
    for (auto const& tune : s.tuning) {
        int const name = lt::setting_by_name(std::string(tune.name));
        if (name < 0) continue;
        int const type = name & lt::settings_pack::type_mask;
        if (type == lt::settings_pack::bool_type_base)
            p.set_bool(name, tune.value != 0);
        else if (type == lt::settings_pack::int_type_base)
            p.set_int(name, tune.value);
    }
    p.set_int(lt::settings_pack::alert_mask,
        lt::alert_category::error | lt::alert_category::status | lt::alert_category::storage
            | lt::alert_category::ip_block);
    return p;
}

std::string hex(lt::sha1_hash const& hash) {
    std::ostringstream out;
    out << hash;
    return out.str();
}

std::string best_hash(lt::info_hash_t const& hashes) {
    return hex(hashes.get_best());
}

bool parse_hash(std::string const& text, lt::sha1_hash& out) {
    if (text.size() != 40) return false;
    char bytes[20];
    for (int i = 0; i < 20; ++i) {
        auto digit = [](char c) -> int {
            if (c >= '0' && c <= '9') return c - '0';
            if (c >= 'a' && c <= 'f') return c - 'a' + 10;
            if (c >= 'A' && c <= 'F') return c - 'A' + 10;
            return -1;
        };
        int high = digit(text[std::size_t(2 * i)]);
        int low = digit(text[std::size_t(2 * i + 1)]);
        if (high < 0 || low < 0) return false;
        bytes[i] = char(high * 16 + low);
    }
    out = lt::sha1_hash(bytes);
    return true;
}

int64_t seconds(lt::time_point at) {
    auto now = lt::clock_type::now();
    return std::chrono::duration_cast<std::chrono::seconds>(at - now).count();
}

} // namespace

Session::Session(Settings const& settings, bool paused) : state_dir_(std::string(settings.state_dir)) {
    lt::session_params params(pack(settings));
    // No listener, discovery or port mapping until the guard chooses a route.
    if (paused) {
        params.settings.set_str(lt::settings_pack::listen_interfaces, "");
        params.settings.set_bool(lt::settings_pack::enable_dht, false);
        params.settings.set_bool(lt::settings_pack::enable_lsd, false);
        params.settings.set_bool(lt::settings_pack::enable_natpmp, false);
        params.settings.set_bool(lt::settings_pack::enable_upnp, false);
    }
#if LIBTORRENT_VERSION_NUM >= 20100
    if (paused) params.flags |= lt::session::paused;
    session_ = std::make_unique<lt::session>(std::move(params));
#else
    session_ = std::make_unique<lt::session>(std::move(params));
    if (paused) session_->pause();
#endif
    if (!state_dir_.empty()) {
        std::error_code ec;
        fs::create_directories(state_dir_, ec);
        load_resume();
    }
}

Session::~Session() {
    save_all();
}

void Session::hold(bool paused) {
    if (paused == session_->is_paused()) return;
    if (paused) session_->pause();
    else session_->resume();
}

bool Session::bound(Settings const& settings) const {
    auto active = session_->get_settings();
    auto wanted = pack(settings);
    using sp = lt::settings_pack;
    if (active.get_str(sp::outgoing_interfaces) != wanted.get_str(sp::outgoing_interfaces)
        || active.get_str(sp::listen_interfaces) != wanted.get_str(sp::listen_interfaces)
        || active.get_int(sp::proxy_type) != wanted.get_int(sp::proxy_type)) return false;
    if (!settings.proxy_host.empty())
        return active.get_str(sp::proxy_hostname) == wanted.get_str(sp::proxy_hostname)
            && active.get_int(sp::proxy_port) == wanted.get_int(sp::proxy_port);
    return session_->is_listening() && listen_error_.empty();
}

rust::Vec<uint8_t> Session::export_torrent(rust::Str hash) const {
    auto h = find(hash);
    if (!h.is_valid() || !h.torrent_file()) throw std::runtime_error("metadata unavailable");
#if LIBTORRENT_VERSION_NUM >= 20100
    auto params = h.get_resume_data(lt::torrent_handle::save_info_dict);
#else
    lt::add_torrent_params params;
    params.ti = h.torrent_file_with_hashes();
    for (auto const& tracker : h.trackers()) {
        params.trackers.push_back(tracker.url);
        params.tracker_tiers.push_back(tracker.tier);
    }
#endif
    auto buffer = lt::write_torrent_file_buf(params, {});
    rust::Vec<uint8_t> out;
    out.reserve(buffer.size());
    for (auto byte : buffer) out.push_back(static_cast<uint8_t>(byte));
    return out;
}

void Session::move_storage(rust::Str hash, rust::Str path) {
    auto h = find(hash);
    if (!h.is_valid()) throw std::runtime_error("torrent no longer exists");
    h.move_storage(std::string(path), lt::move_flags_t::fail_if_exist);
}

void Session::rename_file(rust::Str hash, int32_t index, rust::Str path) {
    auto h = find(hash);
    if (!h.is_valid()) throw std::runtime_error("torrent no longer exists");
    h.rename_file(lt::file_index_t(index), std::string(path));
}

void Session::apply(Settings const& settings) {
    session_->apply_settings(pack(settings));
}

void Session::set_ip_filter(rust::Vec<rust::String> const& ranges) {
    lt::ip_filter filter;
    for (std::size_t i = 0; i + 1 < ranges.size(); i += 2) {
        lt::error_code ec;
        auto const first = lt::make_address(std::string(ranges[i]), ec);
        if (ec) continue;
        auto const last = lt::make_address(std::string(ranges[i + 1]), ec);
        if (ec || first.is_v4() != last.is_v4() || last < first) continue;
        filter.add_rule(first, last, lt::ip_filter::blocked);
    }
    session_->set_ip_filter(std::move(filter));
}

lt::torrent_handle Session::find(rust::Str hash) const {
    lt::sha1_hash wanted;
    if (!parse_hash(std::string(hash), wanted)) return {};
    return session_->find_torrent(wanted);
}

rust::String Session::add_magnet(rust::Str uri, rust::Str save_path, bool paused) {
    lt::error_code ec;
    lt::add_torrent_params p = lt::parse_magnet_uri(std::string(uri), ec);
    if (ec) throw std::runtime_error("not a magnet link: " + ec.message());
    p.flags |= lt::torrent_flags::duplicate_is_error;
    p.save_path = std::string(save_path);
    if (paused) {
        p.flags |= lt::torrent_flags::paused;
        p.flags &= ~lt::torrent_flags::auto_managed;
    }
    lt::torrent_handle h = session_->add_torrent(std::move(p), ec);
    if (ec) throw std::runtime_error(ec.message());
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return rust::String(best_hash(h.info_hashes()));
}

rust::String Session::add_torrent(rust::Slice<const uint8_t> bytes, rust::Str save_path, bool paused, bool skip_check,
                                  bool sequential) {
    lt::error_code ec;
    auto span = lt::span<char const>(reinterpret_cast<char const*>(bytes.data()), std::ptrdiff_t(bytes.size()));
    auto info = std::make_shared<lt::torrent_info>(span, ec, lt::from_span);
    if (ec) throw std::runtime_error("not a torrent: " + ec.message());
    lt::add_torrent_params p;
    p.ti = info;
    p.flags |= lt::torrent_flags::duplicate_is_error;
    p.save_path = std::string(save_path);
    if (paused) {
        p.flags |= lt::torrent_flags::paused;
        p.flags &= ~lt::torrent_flags::auto_managed;
    }
    // The files are already there (cross-seeding, a torrent just created):
    // seed without checking them.
    if (skip_check) p.flags |= lt::torrent_flags::seed_mode;
    if (sequential) p.flags |= lt::torrent_flags::sequential_download;
    lt::torrent_handle h = session_->add_torrent(std::move(p), ec);
    if (ec) throw std::runtime_error(ec.message());
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return rust::String(best_hash(h.info_hashes()));
}

bool Session::remove(rust::Str hash, bool delete_files) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    removed_.insert(std::string(hash));
    session_->remove_torrent(h, delete_files ? lt::session::delete_files : lt::remove_flags_t{});
    if (!state_dir_.empty()) {
        std::error_code ec;
        fs::remove(fs::path(state_dir_) / (std::string(hash) + ".fastresume"), ec);
    }
    return true;
}

bool Session::pause(rust::Str hash) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    h.unset_flags(lt::torrent_flags::auto_managed);
    h.pause(lt::torrent_handle::graceful_pause);
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool Session::resume(rust::Str hash) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    h.set_flags(lt::torrent_flags::auto_managed);
    h.resume();
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool Session::reannounce(rust::Str hash) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    h.force_reannounce();
    return true;
}

bool Session::recheck(rust::Str hash) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    h.force_recheck();
    return true;
}

bool Session::check_then_stop(rust::Str hash) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    // Upload mode: no piece is asked for while it runs to be checked, even
    // when libtorrent finds no file and skips straight past the check.
    h.unset_flags(lt::torrent_flags::auto_managed);
    h.set_flags(lt::torrent_flags::upload_mode | lt::torrent_flags::stop_when_ready);
    check_only_.insert(std::string(hash));
    h.force_recheck();
    h.resume();
    return true;
}

bool Session::set_file_priority(rust::Str hash, int32_t index, int32_t priority) {
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return false;
    auto info = h.torrent_file();
    if (!info || index < 0 || index >= info->num_files() || priority < 0 || priority > 7) return false;
    h.file_priority(lt::file_index_t(index), lt::download_priority_t(std::uint8_t(priority)));
    return true;
}

rust::Vec<Status> Session::statuses() const {
    rust::Vec<Status> out;
    auto all = session_->get_torrent_status([](lt::torrent_status const&) { return true; },
        lt::torrent_handle::query_name | lt::torrent_handle::query_save_path | lt::torrent_handle::query_torrent_file);
    for (auto const& ts : all) {
        Status s;
        s.hash = best_hash(ts.info_hashes);
        s.name = ts.name;
        s.save_path = ts.save_path;
        auto info = ts.torrent_file.lock();
        s.total_size = info ? info->total_size() : ts.total_wanted;
        s.total_wanted = ts.total_wanted;
        s.total_done = ts.total_wanted_done;
        s.progress = ts.progress;
        s.state = int32_t(ts.state);
        s.paused = bool(ts.flags & lt::torrent_flags::paused);
        s.download_rate = ts.download_payload_rate;
        s.upload_rate = ts.upload_payload_rate;
        s.all_time_upload = ts.all_time_upload;
        s.all_time_download = ts.all_time_download;
        s.num_seeds = ts.num_seeds;
        s.num_peers = ts.num_peers;
        s.num_complete = ts.num_complete;
        s.num_incomplete = ts.num_incomplete;
        s.current_tracker = ts.current_tracker;
        s.is_private = info ? info->priv() : false;
        s.has_metadata = ts.has_metadata;
        s.added_time = int64_t(ts.added_time);
        s.completed_time = int64_t(ts.completed_time);
        s.seeding_seconds = int64_t(std::chrono::duration_cast<std::chrono::seconds>(ts.seeding_duration).count());
        s.error = ts.errc ? ts.errc.message() : std::string();
        s.options.queue_position = int32_t(static_cast<int>(ts.queue_position));
        s.options.auto_managed = bool(ts.flags & lt::torrent_flags::auto_managed);
        s.options.sequential = bool(ts.flags & lt::torrent_flags::sequential_download);
        s.options.super_seeding = bool(ts.flags & lt::torrent_flags::super_seeding);
        out.push_back(std::move(s));
    }
    return out;
}

rust::Vec<TrackerInfo> Session::trackers(rust::Str hash) const {
    rust::Vec<TrackerInfo> out;
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return out;
    for (auto const& ae : h.trackers()) {
        TrackerInfo t;
        t.url = ae.url;
        t.tier = ae.tier;
        t.working = false;
        t.updating = false;
        t.seeds = -1;
        t.leeches = -1;
        t.downloaded = -1;
        t.next_announce = 0;
        t.fails = 0;
        t.contacted = false;
        for (auto const& ep : ae.endpoints) {
            for (auto const& ih : ep.info_hashes) {
                if (ih.updating) t.updating = true;
                if (ih.is_working()) t.working = true;
                if (ih.start_sent || ih.fails > 0) t.contacted = true;
                if (!ih.message.empty()) t.message = ih.message;
                if (ih.last_error) t.message = ih.last_error.message();
                if (ih.scrape_complete >= 0) t.seeds = ih.scrape_complete;
                if (ih.scrape_incomplete >= 0) t.leeches = ih.scrape_incomplete;
                if (ih.scrape_downloaded >= 0) t.downloaded = ih.scrape_downloaded;
                t.fails = std::max<int32_t>(t.fails, ih.fails);
                int64_t next = seconds(ih.next_announce);
                if (next > 0 && (t.next_announce == 0 || next < t.next_announce)) t.next_announce = next;
            }
        }
        out.push_back(std::move(t));
    }
    return out;
}

rust::Vec<FileInfo> Session::files(rust::Str hash) const {
    rust::Vec<FileInfo> out;
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return out;
    auto info = h.torrent_file();
    if (!info) return out;
    auto const& storage = info->files();
#if LIBTORRENT_VERSION_NUM >= 20100
    auto renames = h.get_renamed_files();
#endif
    std::vector<std::int64_t> progress;
    h.file_progress(progress, lt::torrent_handle::piece_granularity);
    auto priorities = h.get_file_priorities();
    for (auto index : storage.file_range()) {
        if (storage.pad_file_at(index)) continue;
        FileInfo f;
        int i = static_cast<int>(index);
        f.index = i;
#if LIBTORRENT_VERSION_NUM >= 20100
        f.path = renames.file_path(storage, index);
#else
        f.path = storage.file_path(index);
#endif
        f.size = storage.file_size(index);
        f.done = std::size_t(i) < progress.size() ? progress[std::size_t(i)] : 0;
        f.priority = std::size_t(i) < priorities.size() ? int32_t(std::uint8_t(priorities[std::size_t(i)])) : 4;
        out.push_back(std::move(f));
    }
    return out;
}

rust::Vec<PeerInfo> Session::peers(rust::Str hash) const {
    rust::Vec<PeerInfo> out;
    lt::torrent_handle h = find(hash);
    if (!h.is_valid()) return out;
    std::vector<lt::peer_info> list;
    h.get_peer_info(list);
    for (auto const& p : list) {
        PeerInfo r;
        r.ip = p.ip.address().to_string();
        r.port = p.ip.port();
        r.client = p.client;
        r.progress = p.progress;
        r.down = p.payload_down_speed;
        r.up = p.payload_up_speed;
        std::string flags;
        if (p.flags & lt::peer_info::seed) flags += "S";
        if (p.flags & lt::peer_info::rc4_encrypted || p.flags & lt::peer_info::plaintext_encrypted) flags += "E";
        if (p.flags & lt::peer_info::utp_socket) flags += "P";
        if (p.source & lt::peer_info::dht) flags += "H";
        if (p.source & lt::peer_info::pex) flags += "X";
        if (p.source & lt::peer_info::lsd) flags += "L";
        if (p.source & lt::peer_info::tracker) flags += "T";
        if (p.flags & lt::peer_info::local_connection) flags += "O";
        r.flags = flags;
        out.push_back(std::move(r));
    }
    return out;
}

void Session::write_resume(lt::add_torrent_params const& params) {
    if (state_dir_.empty()) return;
    std::string hash = best_hash(params.info_hashes);
    if (removed_.count(hash)) return;
    std::vector<char> buffer = lt::write_resume_data_buf(params);
    std::string name = hash + ".fastresume";
    fs::path final_path = fs::path(state_dir_) / name;
    fs::path temporary = final_path;
    temporary += ".tmp";
    {
        std::ofstream out(temporary, std::ios::binary | std::ios::trunc);
        out.write(buffer.data(), std::streamsize(buffer.size()));
    }
    std::error_code ec;
    fs::rename(temporary, final_path, ec);
}

void Session::load_resume() {
    std::error_code ec;
    std::vector<fs::path> files;
    for (auto const& entry : fs::directory_iterator(state_dir_, ec)) {
        if (entry.path().extension() == ".fastresume") files.push_back(entry.path());
    }
    // Added in the saved queue's order, they take their places again; the
    // rest after them. Each file's place is looked up once.
    auto order = read_queue();
    std::unordered_map<std::string, std::size_t> places;
    for (std::size_t i = 0; i < order.size(); ++i) places.emplace(order[i], i);
    std::vector<std::pair<std::size_t, fs::path>> placed;
    placed.reserve(files.size());
    for (auto& path : files) {
        auto at = places.find(path.stem().string());
        placed.emplace_back(at == places.end() ? order.size() : at->second, std::move(path));
    }
    std::stable_sort(placed.begin(), placed.end(), [](auto const& a, auto const& b) { return a.first < b.first; });
    files.clear();
    for (auto& entry : placed) files.push_back(std::move(entry.second));
    for (auto const& path : files) {
        std::ifstream in(path, std::ios::binary);
        std::vector<char> buffer((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
        lt::error_code parse_error;
        lt::add_torrent_params p = lt::read_resume_data(buffer, parse_error);
        if (parse_error) continue;
        session_->async_add_torrent(std::move(p));
    }
}

rust::Vec<rust::String> Session::poll() {
    rust::Vec<rust::String> problems;
    std::vector<lt::alert*> alerts;
    session_->post_session_stats();
    session_->pop_alerts(&alerts);
    for (lt::alert* a : alerts) {
        remember(a);
        if (auto* saved = lt::alert_cast<lt::save_resume_data_alert>(a)) {
            write_resume(saved->params);
        } else if (auto* stats = lt::alert_cast<lt::session_stats_alert>(a)) {
            auto const index = lt::find_metric_idx("dht.dht_nodes");
            if (index >= 0 && index < stats->counters().size()) dht_nodes_ = stats->counters()[index];
        } else if (lt::alert_cast<lt::file_rename_failed_alert>(a)
                   || lt::alert_cast<lt::storage_moved_failed_alert>(a)
                   || lt::alert_cast<lt::torrent_delete_failed_alert>(a)) {
            problems.push_back(rust::String(a->message()));
        } else if (auto* failed = lt::alert_cast<lt::listen_failed_alert>(a)) {
            listen_error_ = failed->message();
            problems.push_back(rust::String(listen_error_));
        } else if (lt::alert_cast<lt::listen_succeeded_alert>(a)) {
            listen_error_.clear();
        } else if (auto* added = lt::alert_cast<lt::add_torrent_alert>(a)) {
            if (added->error) problems.push_back(rust::String(added->message()));
            else removed_.erase(best_hash(added->handle.info_hashes()));
        } else if (auto* checked = lt::alert_cast<lt::torrent_checked_alert>(a)) {
            std::string hash = best_hash(checked->handle.info_hashes());
            if (check_only_.erase(hash)) {
                checked->handle.pause(lt::torrent_handle::graceful_pause);
                checked->handle.unset_flags(lt::torrent_flags::upload_mode | lt::torrent_flags::stop_when_ready);
                checked->handle.save_resume_data(lt::torrent_handle::save_info_dict);
            }
        } else if (auto* external = lt::alert_cast<lt::external_ip_alert>(a)) {
            if (external->external_address.is_v4()) external_v4_ = external->external_address.to_string();
        } else if (auto* error = lt::alert_cast<lt::torrent_error_alert>(a)) {
            problems.push_back(rust::String(error->message()));
        }
    }
    return problems;
}

// Keeps what an alert says for the log: qBittorrent's levels, 2 info and
// 4 warning; a blocked peer goes to the peers log.
void Session::remember(lt::alert const* a) {
    if (lt::alert_cast<lt::session_stats_alert>(a) || lt::alert_cast<lt::save_resume_data_alert>(a)) return;
    if (said_.size() >= 2000) said_.pop_front();
    if (auto const* blocked = lt::alert_cast<lt::peer_blocked_alert>(a)) {
        said_.push_back(Said{true, 4, a->message(), blocked->endpoint.address().to_string()});
        return;
    }
    int32_t const level = (a->category() & lt::alert_category::error) ? 4 : 2;
    said_.push_back(Said{false, level, a->message(), std::string()});
}

rust::Vec<LogLine> Session::take_log() {
    rust::Vec<LogLine> out;
    for (auto const& said : said_) {
        LogLine line;
        line.peer = said.peer;
        line.level = said.level;
        line.message = rust::String(said.message);
        line.ip = rust::String(said.ip);
        out.push_back(std::move(line));
    }
    said_.clear();
    return out;
}

void Session::save_changed() {
    write_queue();
    for (auto const& h : session_->get_torrents()) {
        if (h.need_save_resume_data()) h.save_resume_data(lt::torrent_handle::save_info_dict);
    }
}

void Session::save_all() {
    if (state_dir_.empty() || !session_) return;
    write_queue();
    int outstanding = 0;
    for (auto const& h : session_->get_torrents()) {
        if (!h.is_valid()) continue;
        h.save_resume_data(lt::torrent_handle::save_info_dict);
        ++outstanding;
    }
    auto deadline = lt::clock_type::now() + std::chrono::seconds(5);
    while (outstanding > 0 && lt::clock_type::now() < deadline) {
        if (!session_->wait_for_alert(std::chrono::milliseconds(200))) continue;
        std::vector<lt::alert*> alerts;
        session_->pop_alerts(&alerts);
        for (lt::alert* a : alerts) {
            if (auto* saved = lt::alert_cast<lt::save_resume_data_alert>(a)) {
                write_resume(saved->params);
                --outstanding;
            } else if (lt::alert_cast<lt::save_resume_data_failed_alert>(a)) {
                --outstanding;
            }
        }
    }
}

rust::String Session::listen_error() const {
    return rust::String(listen_error_);
}

rust::String Session::external_address() const {
    return rust::String(external_v4_);
}

std::unique_ptr<Session> new_session(Settings const& settings, bool paused) {
    return std::make_unique<Session>(settings, paused);
}

rust::String libtorrent_version() {
    return rust::String(lt::version());
}

} // namespace riptide

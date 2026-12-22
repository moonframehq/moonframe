// Per-torrent options and the queue: rate limits, download order, super
// seeding, force start, queue moves, and the queue's order kept across a
// restart (libtorrent's resume data does not hold it).

#include "moonframe-libtorrent/include/shim.h"
#include "moonframe-libtorrent/src/bridge.rs.h"

#include <algorithm>
#include <filesystem>
#include <fstream>
#include <sstream>

#include <libtorrent/torrent_info.hpp>
#include <libtorrent/torrent_status.hpp>

namespace fs = std::filesystem;

namespace riptide {

namespace {

std::string hex(lt::info_hash_t const& hashes) {
    std::ostringstream out;
    out << hashes.get_best();
    return out.str();
}

// Riptide's toggles, as Rust numbers them (`Toggle`).
enum : int32_t { sequential = 0, super_seeding = 1, force_start = 2 };
// Where a queue move goes (`Move`).
enum : int32_t { up = 0, down = 1, top = 2, bottom = 3 };

} // namespace

void queue_settings(lt::settings_pack& p, Queue const& queue) {
    using sp = lt::settings_pack;
    if (!queue.enabled) {
        // No queue: every torrent the user started runs.
        p.set_int(sp::active_downloads, -1);
        p.set_int(sp::active_seeds, -1);
        p.set_int(sp::active_limit, -1);
        p.set_bool(sp::dont_count_slow_torrents, false);
        return;
    }
    p.set_int(sp::active_downloads, queue.downloads);
    p.set_int(sp::active_seeds, queue.seeds);
    p.set_int(sp::active_limit, queue.total);
    p.set_bool(sp::dont_count_slow_torrents, queue.ignore_slow);
    p.set_int(sp::inactive_down_rate, std::max(queue.slow_down, 0));
    p.set_int(sp::inactive_up_rate, std::max(queue.slow_up, 0));
    p.set_int(sp::auto_manage_startup, std::max(queue.slow_seconds, 0));
}

bool Session::set_limits(rust::Str hash, int32_t up, int32_t down) {
    auto h = find(hash);
    if (!h.is_valid()) return false;
    h.set_upload_limit(std::max(up, 0));
    h.set_download_limit(std::max(down, 0));
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool Session::set_option(rust::Str hash, int32_t option, bool on) {
    auto h = find(hash);
    if (!h.is_valid()) return false;
    switch (option) {
    case sequential:
        if (on) h.set_flags(lt::torrent_flags::sequential_download);
        else h.unset_flags(lt::torrent_flags::sequential_download);
        break;
    case super_seeding:
        if (on) h.set_flags(lt::torrent_flags::super_seeding);
        else h.unset_flags(lt::torrent_flags::super_seeding);
        break;
    case force_start:
        // Forced: out of the queue's hands. Not forced: started again
        // under its limits, which may queue it.
        if (on) h.unset_flags(lt::torrent_flags::auto_managed);
        else h.set_flags(lt::torrent_flags::auto_managed);
        h.resume();
        break;
    default:
        return false;
    }
    h.save_resume_data(lt::torrent_handle::save_info_dict);
    return true;
}

bool Session::set_first_last(rust::Str hash, bool on) {
    auto h = find(hash);
    if (!h.is_valid()) return false;
    auto info = h.torrent_file();
    if (!info) return false;
    auto files = h.get_file_priorities();
    if (!on) {
        // File priorities set again reset every piece's to follow them.
        h.prioritize_files(files);
        return true;
    }
    auto pieces = h.get_piece_priorities();
    auto const& storage = info->files();
    for (auto index : storage.file_range()) {
        auto i = std::size_t(static_cast<int>(index));
        auto size = storage.file_size(index);
        if (storage.pad_file_at(index) || size == 0) continue;
        if (i < files.size() && files[i] == lt::dont_download) continue;
        for (auto offset : {std::int64_t(0), size - 1}) {
            auto piece = std::size_t(static_cast<int>(storage.map_file(index, offset, 1).piece));
            if (piece < pieces.size()) pieces[piece] = lt::top_priority;
        }
    }
    h.prioritize_pieces(pieces);
    return true;
}

bool Session::queue_move(rust::Str hash, int32_t to) {
    auto h = find(hash);
    if (!h.is_valid() || static_cast<int>(h.status({}).queue_position) < 0) return false;
    switch (to) {
    case up: h.queue_position_up(); break;
    case down: h.queue_position_down(); break;
    case top: h.queue_position_top(); break;
    case bottom: h.queue_position_bottom(); break;
    default: return false;
    }
    write_queue();
    return true;
}

void Session::write_queue() const {
    if (state_dir_.empty() || !session_) return;
    auto all = session_->get_torrent_status([](lt::torrent_status const& s) {
        return static_cast<int>(s.queue_position) >= 0;
    }, {});
    // Nothing queued may only mean the torrents are still loading: keep
    // the order saved.
    if (all.empty()) return;
    std::sort(all.begin(), all.end(), [](auto const& a, auto const& b) {
        return a.queue_position < b.queue_position;
    });
    fs::path file = fs::path(state_dir_) / "queue";
    fs::path temporary = file;
    temporary += ".tmp";
    {
        std::ofstream out(temporary, std::ios::trunc);
        for (auto const& s : all) out << hex(s.info_hashes) << '\n';
    }
    std::error_code ec;
    fs::rename(temporary, file, ec);
}

std::vector<std::string> Session::read_queue() const {
    std::vector<std::string> order;
    std::ifstream in(fs::path(state_dir_) / "queue");
    for (std::string line; std::getline(in, line);) {
        if (!line.empty()) order.push_back(line);
    }
    return order;
}

} // namespace riptide

// Riptide's bridge to libtorrent-rasterbar 2.x: one session, the few calls
// the app needs, and plain structs back (see src/lib.rs for the Rust side).
#pragma once

#include <deque>
#include <memory>
#include <set>
#include <string>
#include <vector>

#include "rust/cxx.h"

#include <libtorrent/session.hpp>

namespace riptide {

struct Settings;
struct Status;
struct TrackerInfo;
struct FileInfo;
struct PeerInfo;
struct LogLine;
struct Queue;

class Session {
public:
    Session(Settings const& settings, bool paused);
    void hold(bool paused);
    bool bound(Settings const& settings) const;
    rust::Vec<uint8_t> export_torrent(rust::Str hash) const;
    int64_t dht_nodes() const { return dht_nodes_; }
    void move_storage(rust::Str hash, rust::Str path);
    void rename_file(rust::Str hash, int32_t index, rust::Str path);
    ~Session();

    void apply(Settings const& settings);
    rust::String add_magnet(rust::Str uri, rust::Str save_path, bool paused);
    rust::String add_torrent(rust::Slice<const uint8_t> bytes, rust::Str save_path, bool paused, bool skip_check, bool sequential);
    bool remove(rust::Str hash, bool delete_files);
    bool pause(rust::Str hash);
    bool resume(rust::Str hash);
    bool reannounce(rust::Str hash);
    bool recheck(rust::Str hash);
    // Starts a stopped torrent only to check its files, and stops it again
    // once checked, before anything downloads.
    bool check_then_stop(rust::Str hash);
    bool set_file_priority(rust::Str hash, int32_t index, int32_t priority);
    rust::Vec<Status> statuses() const;
    // Per-torrent options and the queue (src/options.cpp).
    bool set_limits(rust::Str hash, int32_t up, int32_t down);
    bool set_option(rust::Str hash, int32_t option, bool on);
    bool set_first_last(rust::Str hash, bool on);
    bool queue_move(rust::Str hash, int32_t to);
    rust::Vec<TrackerInfo> trackers(rust::Str hash) const;
    rust::Vec<FileInfo> files(rust::Str hash) const;
    rust::Vec<PeerInfo> peers(rust::Str hash) const;
    // Handles alerts: writes resume data, and returns what went wrong.
    rust::Vec<rust::String> poll();
    // Asks every torrent that changed to save its resume data.
    void save_changed();
    // Saves every torrent's resume data and waits for it (on quit).
    void save_all();
    rust::String listen_error() const;
    // What libtorrent said since the last call, for the engine log.
    rust::Vec<LogLine> take_log();
    // The IPv4 address trackers last said they saw us at; empty until one
    // has.
    rust::String external_address() const;
    // Blocks every address from each pair's first to its second.
    void set_ip_filter(rust::Vec<rust::String> const& ranges);
    // What src/details.cpp reads and changes.
    lt::torrent_handle handle(rust::Str hash) const { return find(hash); }
    lt::session& lt_session() { return *session_; }

private:
    lt::torrent_handle find(rust::Str hash) const;
    void write_resume(lt::add_torrent_params const& params);
    void load_resume();
    void remember(lt::alert const* alert);

    // An alert kept for the log until taken.
    struct Said {
        bool peer;
        int32_t level;
        std::string message;
        std::string ip;
    };
    // The download queue's order, kept in `queue` beside the resume data:
    // libtorrent's resume data does not hold it.
    void write_queue() const;
    std::vector<std::string> read_queue() const;

    std::unique_ptr<lt::session> session_;
    int64_t dht_nodes_ = 0;
    std::string state_dir_;
    std::string listen_error_;
    std::string external_v4_;
    // Torrents removed since they were added: a save of their resume data
    // still on its way is dropped, not written back.
    std::set<std::string> removed_;
    // Torrents started only to be checked: stopped again once checked.
    std::set<std::string> check_only_;
    std::deque<Said> said_;
};

// The queue's limits into a settings pack (src/options.cpp).
void queue_settings(lt::settings_pack& pack, Queue const& queue);

std::unique_ptr<Session> new_session(Settings const& settings, bool paused);
rust::String libtorrent_version();

} // namespace riptide

import Foundation
import MoonKit
import Network
import Observation

/// The computer that runs the window: one JSON message a line, as
/// `crates/simple-host` reads and writes them. Only for trying it in a
/// simulator, where 127.0.0.1 is the Mac: nothing here is encrypted or
/// paired, which `plans/simple-mobile.md` has the relay do.
@Observable
final class Connection {
    enum State: Equatable {
        case connecting, connected
        case away(String)
    }

    /// The screen the computer draws for.
    struct Screen: Equatable {
        var width: Int
        var height: Int
        var dark: Bool
    }

    /// The longest line taken: a tree is bounded over there too.
    private static let longest = 16 * 1024 * 1024

    private(set) var state = State.connecting
    /// Whether a window was ever shown: it stays on screen, dimmed, while
    /// the computer is away.
    private(set) var hasWindow = false
    /// Why the last tap did nothing, until the next one works.
    private(set) var problem: String?
    @ObservationIgnored private(set) lazy var workspace = Workspace(remote: { [weak self] act, value in
        self?.act(act, value) ?? false
    })

    @ObservationIgnored private var link: NWConnection?
    @ObservationIgnored private var unread = Data()
    @ObservationIgnored private var screen: Screen?
    private let port: NWEndpoint.Port
    private let window: String

    init(port: UInt16, window: String) {
        self.port = NWEndpoint.Port(rawValue: port) ?? 7373
        self.window = window
    }

    /// Keeps a connection until the task is cancelled.
    func run() async {
        while !Task.isCancelled {
            if link == nil { open() }
            try? await Task.sleep(for: .seconds(1))
        }
        link?.cancel()
        link = nil
    }

    func show(on screen: Screen) {
        guard screen != self.screen, screen.width > 0, screen.height > 0 else { return }
        self.screen = screen
        if state == .connected { sendScreen() }
    }

    private func open() {
        let link = NWConnection(host: "127.0.0.1", port: port, using: .tcp)
        self.link = link
        unread = Data()
        link.stateUpdateHandler = { [weak self, weak link] state in
            MainActor.assumeIsolated {
                guard let self, let link, self.link === link else { return }
                switch state {
                case .ready:
                    self.state = .connected
                    self.sendScreen()
                    self.receive(on: link)
                case .waiting(let error), .failed(let error): self.lose(error.localizedDescription)
                default: break
                }
            }
        }
        link.start(queue: .main)
    }

    private func lose(_ why: String) {
        link?.cancel()
        link = nil
        state = .away(why)
        workspace.lostAnswers()
    }

    private func receive(on link: NWConnection) {
        link.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { [weak self, weak link] data, _, done, error in
            MainActor.assumeIsolated {
                guard let self, let link, self.link === link else { return }
                if let data { self.take(data) }
                if done || error != nil || self.unread.count > Self.longest {
                    self.lose(error?.localizedDescription ?? "The computer closed the connection")
                } else {
                    self.receive(on: link)
                }
            }
        }
    }

    private func take(_ data: Data) {
        unread.append(data)
        while let end = unread.firstIndex(of: UInt8(ascii: "\n")) {
            read(Data(unread[unread.startIndex..<end]))
            unread = Data(unread[unread.index(after: end)...])
        }
    }

    private func read(_ line: Data) {
        guard let message = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { return }
        if let why = message["failed"] as? String {
            problem = why
        } else if let styles = message["styles"], let data = try? JSONSerialization.data(withJSONObject: styles) {
            try? workspace.style(remote: data)
        } else if let view = message["view"], let data = try? JSONSerialization.data(withJSONObject: view, options: .fragmentsAllowed) {
            try? workspace.show(remote: data)
            hasWindow = true
        } else if message["answered"] != nil {
            workspace.heardAnswer()
        }
    }

    private func act(_ act: String, _ value: LuauValue?) -> Bool {
        problem = nil
        var message: [String: Any] = ["act": act]
        if let value { message["value"] = value.json }
        return send(message)
    }

    private func sendScreen() {
        guard let screen else { return }
        send(["show": [
            "mod": window, "platform": "ios", "renderer": "swiftui",
            "width": screen.width, "height": screen.height, "dark": screen.dark,
        ] as [String: Any]])
    }

    @discardableResult
    private func send(_ message: [String: Any]) -> Bool {
        guard state == .connected, var line = try? JSONSerialization.data(withJSONObject: message) else { return false }
        line.append(UInt8(ascii: "\n"))
        link?.send(content: line, completion: .contentProcessed { _ in })
        return true
    }
}

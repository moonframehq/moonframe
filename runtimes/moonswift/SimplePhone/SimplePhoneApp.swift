import MoonKit
import MoonUI
import SwiftUI

/// Simple on a phone, as far as step 1 of `plans/simple-mobile.md` goes: one
/// window of a computer's, drawn here with the system's own controls. The
/// computer runs its Luau; none is sent, and none runs here.
@main
struct SimplePhoneApp: App {
    @State private var connection: Connection

    init() {
        let environment = ProcessInfo.processInfo.environment
        let port = environment["SIMPLE_PORT"].flatMap(UInt16.init) ?? 7373
        _connection = State(initialValue: Connection(port: port, window: environment["SIMPLE_WINDOW"] ?? "window-1"))
    }

    var body: some Scene {
        WindowGroup {
            RemoteWindow(connection: connection)
                .task { await connection.run() }
        }
    }
}

struct RemoteWindow: View {
    let connection: Connection

    var body: some View {
        VStack(spacing: 0) {
            StatusLine(state: connection.state, problem: connection.problem, sending: connection.workspace.isAnswering)
            if connection.hasWindow {
                canvas.opacity(isAway ? 0.5 : 1).disabled(isAway)
            } else {
                // The canvas measures the screen the computer draws for.
                canvas.hidden().overlay { waiting }
            }
        }
        .onChange(of: connection.workspace.context, initial: true) { _, context in
            connection.show(on: .init(width: Int(context.width), height: Int(context.height), dark: context.dark))
        }
    }

    private var canvas: some View { MoonCanvas().environment(connection.workspace) }

    private var isAway: Bool { connection.state != .connected }

    @ViewBuilder private var waiting: some View {
        if case .away = connection.state {
            ContentUnavailableView("Your computer is away", systemImage: "desktopcomputer.trianglebadge.exclamationmark")
        } else {
            ProgressView()
        }
    }
}

private struct StatusLine: View {
    let state: Connection.State
    let problem: String?
    let sending: Bool

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(state == .connected ? .green : .secondary).frame(width: 7, height: 7)
            Text(text).lineLimit(1)
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("connection")
        .accessibilityValue(sending ? "Sending" : "")
    }

    private var text: String {
        if let problem { return problem }
        return switch state {
        case .connecting: "Connecting…"
        case .connected: "Connected to this Mac"
        case .away: "Away. Trying again…"
        }
    }
}

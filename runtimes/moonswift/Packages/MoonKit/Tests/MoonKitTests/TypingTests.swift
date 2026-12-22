#if os(macOS)
import AppKit
import MoonKit
import MoonUI
import SwiftUI
import Testing

/// A background program's text field while its answers land between one key
/// and the next.
@MainActor
struct TypingTests {
    @Test func keysTypedWhileItAnswersAllStay() async throws {
        let workspace = Workspace(program: """
        return mod {
            init = function() return { note = "" } end,
            update = function(state, msg)
                state.note = msg.value
                return state
            end,
            view = function(state)
                return ui.input { value = state.note, change = "note" }
            end,
        }
        """, background: true)
        workspace.reload()
        // Never ordered in, so nothing shows.
        let window = NSWindow(
            contentRect: .init(x: 0, y: 0, width: 300, height: 100), styleMask: [.titled], backing: .buffered, defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: MoonInline().environment(workspace))
        defer { window.close(); workspace.stop() }

        var found: NSTextField?
        for _ in 0 ..< 200 where found == nil {
            try await Task.sleep(for: .milliseconds(10))
            window.contentView?.layoutSubtreeIfNeeded()
            found = window.contentView.flatMap(Self.field)
        }
        let field = try #require(found, "\(workspace.problems)")
        #expect(window.makeFirstResponder(field))
        let editor = try #require(field.currentEditor() as? NSTextView)

        // Waits of many lengths, so that some answers land right after a key.
        for round in 0 ..< 10 {
            editor.selectAll(nil)
            editor.insertText("", replacementRange: editor.selectedRange())
            try await settle(workspace)
            var typed = ""
            for index in 0 ..< 30 {
                let key = String(UnicodeScalar(UInt8(97 + index % 26)))
                editor.insertText(key, replacementRange: editor.selectedRange())
                typed += key
                try await Task.sleep(for: .microseconds((index * 7 + round * 13) % 40 * 100))
            }
            try await settle(workspace)
            #expect(editor.string == typed, "Round \(round)")
        }
    }

    private func settle(_ workspace: Workspace) async throws {
        for _ in 0 ..< 3 {
            try await Task.sleep(for: .milliseconds(20))
            while workspace.isAnswering { try await Task.sleep(for: .milliseconds(5)) }
        }
    }

    private static func field(in view: NSView) -> NSTextField? {
        if let field = view as? NSTextField, field.isEditable { return field }
        return view.subviews.lazy.compactMap { field(in: $0) }.first
    }
}
#endif

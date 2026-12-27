import Foundation
import SwiftUI
import Testing

@testable import MoonKit
@testable import MoonUI

/// A window another computer runs, drawn here.
@Suite("Remote")
struct RemoteTests {
    private func json(_ text: String) -> Data { Data(text.utf8) }

    @Test func aTreeSentHereIsDrawn() throws {
        let workspace = Workspace(remote: { _, _ in true })
        try workspace.show(remote: json(#"""
        {"type":"column","children":[
            {"type":"text","text":"Spain"},
            {"type":"row","selected":true,"msg":{"act":"a1"},"children":[{"type":"text","text":"Madrid"}]},
            {"type":"map","pins":[{"lat":40.4,"lon":-3.7,"msg":{"act":"a2"}}]}
        ]}
        """#))
        let tree = try #require(workspace.drawing(of: Workspace.shell).tree)
        #expect(tree.kind == .column)
        #expect(tree.children.map(\.kind) == [.text, .row, .map])
        #expect(tree.children[1].props["selected"] == .bool(true))
        #expect(tree.children[1].children.first?.text == "Madrid")
        // The system's map draws it, so it is no gap.
        #expect(!tree.hasGaps)
    }

    @Test func onlyAControlsNameGoesBack() {
        var sent: [(String, LuauValue?)] = []
        let workspace = Workspace(remote: { sent.append(($0, $1)); return true })
        let act = LuauValue.fields(["act": .string("a1")])
        workspace.send(act, to: Workspace.shell, from: nil)
        workspace.send(event(act, value: .string("Peru"))!, to: Workspace.shell, from: nil)
        // Not something the computer offered.
        workspace.send(.fields(["quit": .bool(true)]), to: "app:quit", from: nil)
        #expect(sent.map(\.0) == ["a1", "a1"])
        #expect(sent.map(\.1) == [nil, .string("Peru")])
    }

    @Test func whatIsTypedWaitsForEveryAnswer() {
        let workspace = Workspace(remote: { _, _ in true })
        let act = LuauValue.fields(["act": .string("a1")])
        workspace.send(act, to: Workspace.shell, from: nil)
        workspace.send(act, to: Workspace.shell, from: nil)
        workspace.heardAnswer()
        #expect(workspace.isAnswering && workspace.settled == 0)
        workspace.heardAnswer()
        #expect(!workspace.isAnswering && workspace.settled == 1)
        workspace.send(act, to: Workspace.shell, from: nil)
        workspace.lostAnswers()
        #expect(!workspace.isAnswering && workspace.settled == 2)
    }

    @Test func theLookComesAlong() throws {
        let workspace = Workspace(remote: { _, _ in true })
        try workspace.style(remote: json(##"{"sheet":{"colors":{"accent":"#ff0000"}},"rules":{".own":{"radius":4}}}"##))
        #expect(workspace.stylesheet.paint("accent", dark: false) != nil)
    }

    @Test func aTreeThatIsNoneIsRefused() {
        let workspace = Workspace(remote: { _, _ in true })
        #expect(throws: (any Error).self) { try workspace.show(remote: json("{")) }
    }

    @Test func numbersAndTruthsStayApart() throws {
        let value = try LuauValue(json: json(#"{"one":1,"yes":true,"none":null}"#))
        #expect(value["one"] == .number(1))
        #expect(value["yes"] == .bool(true))
        #expect(value["none"] == nil)
        let back = try JSONSerialization.data(withJSONObject: value.json, options: .sortedKeys)
        #expect(String(decoding: back, as: UTF8.self) == #"{"one":1,"yes":true}"#)
    }
}

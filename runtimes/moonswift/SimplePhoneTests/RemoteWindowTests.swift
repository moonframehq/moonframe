import XCTest

/// Real taps on a window the Mac runs. `just simple-phone-test` starts the
/// server these need (`crates/simple-host/examples/serve.rs`).
final class RemoteWindowTests: XCTestCase {
    @MainActor
    func testWhatIsTappedAndTypedIsKeptByTheComputer() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let madrid = app.buttons["Madrid booked"].firstMatch
        XCTAssertTrue(madrid.waitForExistence(timeout: 20), app.debugDescription)
        madrid.tap()
        app.buttons["Pin 3"].firstMatch.tap()

        let note = app.textFields.firstMatch
        note.tap()
        note.typeText("Bring the tent")
        XCTAssertEqual(note.value as? String, "Bring the tent")
        // The computer may be behind: only what it answered is kept for sure.
        let connection = app.descendants(matching: .any)["connection"].firstMatch
        let answered = expectation(for: NSPredicate(format: "value == ''"), evaluatedWith: connection)
        wait(for: [answered], timeout: 30)
        attach(app, "typed")

        // Opened again, it has only what the computer kept.
        app.terminate()
        app.launch()
        XCTAssertTrue(madrid.waitForExistence(timeout: 20))
        XCTAssertEqual(app.textFields.firstMatch.value as? String, "Bring the tent")
        attach(app, "again")
    }

    @MainActor
    private func attach(_ app: XCUIApplication, _ name: String) {
        let picture = XCTAttachment(screenshot: app.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }
}

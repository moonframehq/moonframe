// Live macOS Accessibility, keyboard, IME dead-key composition, and post-review
// focus verification probe for physical-Mac GPUI and Rune windows.
import AppKit
import ApplicationServices
import Foundation

enum ProbeError: Error, CustomStringConvertible {
    case usage
    case permissions
    case notFront(String)
    case missingElement(String)
    case eventFailed(String)

    var description: String {
        switch self {
        case .usage: return "usage: ax_focus_probe <pid> <component_path>"
        case .permissions: return "missing AX or CGEvent permission"
        case .notFront(let s): return "target not frontmost: \(s)"
        case .missingElement(let s): return "missing AX element: \(s)"
        case .eventFailed(let s): return "event failed: \(s)"
        }
    }
}

struct FoundElement {
    let node: AXUIElement
    let role: String
    let title: String
    let frame: CGRect
}

final class Probe {
    let pid: pid_t
    let app: AXUIElement
    let componentPath: String
    var rows: [[String: Any]] = []

    init(_ pid: pid_t, _ componentPath: String) {
        self.pid = pid
        self.app = AXUIElementCreateApplication(pid)
        self.componentPath = componentPath
    }

    func log(_ step: String, _ data: [String: Any]) {
        var row = data
        row["step"] = step
        rows.append(row)
    }

    func pause(_ sec: TimeInterval) {
        RunLoop.current.run(until: Date(timeIntervalSinceNow: sec))
    }

    func attr(_ el: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        let st = AXUIElementCopyAttributeValue(el, name as CFString, &value)
        return st == .success ? value : nil
    }

    func bounds(_ el: AXUIElement) -> CGRect? {
        guard let posVal = attr(el, kAXPositionAttribute),
              let sizeVal = attr(el, kAXSizeAttribute),
              CFGetTypeID(posVal) == AXValueGetTypeID(),
              CFGetTypeID(sizeVal) == AXValueGetTypeID()
        else { return nil }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(posVal as! AXValue, .cgPoint, &pt),
              AXValueGetValue(sizeVal as! AXValue, .cgSize, &sz)
        else { return nil }
        return CGRect(origin: pt, size: sz)
    }

    func bringFront() throws {
        guard let running = NSRunningApplication(processIdentifier: pid) else {
            throw ProbeError.notFront("no running app for pid \(pid)")
        }
        AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        running.activate(options: [.activateAllWindows])
        for _ in 0..<30 {
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid {
                pause(0.2)
                return
            }
            AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            running.activate(options: [.activateAllWindows])
            pause(0.1)
        }
        throw ProbeError.notFront("timed out activating pid \(pid)")
    }

    func queryFocused(_ step: String) -> [String: Any] {
        var report: [String: Any] = [:]
        func read(_ owner: AXUIElement, _ key: String) {
            var value: CFTypeRef?
            let st = AXUIElementCopyAttributeValue(owner, kAXFocusedUIElementAttribute as CFString, &value)
            report[key + "Status"] = st.rawValue
            guard st == .success, let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return }
            let target = value as! AXUIElement
            var ownerPid: pid_t = 0
            guard AXUIElementGetPid(target, &ownerPid) == .success, ownerPid == pid else {
                report[key + "ForeignPid"] = ownerPid
                return
            }
            report[key] = attr(target, kAXRoleAttribute) as? String ?? ""
            if let v = attr(target, kAXValueAttribute) as? String {
                report[key + "Value"] = v
            }
            if let f = attr(target, kAXFocusedAttribute) as? Bool {
                report[key + "Focused"] = f
            }
        }
        read(AXUIElementCreateSystemWide(), "system")
        read(app, "app")
        log(step, report)
        return report
    }

    func scan(_ step: String) -> (fields: [[String: Any]], buttons: [FoundElement], texts: [String]) {
        var fields: [[String: Any]] = []
        var buttons: [FoundElement] = []
        var texts: [String] = []
        var budget = 600

        func visit(_ node: AXUIElement, _ depth: Int) {
            guard depth < 24, budget > 0 else { return }
            budget -= 1
            let role = attr(node, kAXRoleAttribute) as? String ?? ""
            if role == "AXTextField" || role == "AXTextArea" || role == "AXSearchField" {
                var info: [String: Any] = ["role": role]
                info["focused"] = attr(node, kAXFocusedAttribute) as? Bool
                let names = [kAXTitleAttribute, kAXDescriptionAttribute, kAXPlaceholderValueAttribute]
                    .compactMap { attr(node, $0) as? String }
                    .filter { !$0.isEmpty }
                info["names"] = names
                if let text = attr(node, kAXValueAttribute) as? String {
                    info["value"] = text
                }
                if let sel = attr(node, kAXSelectedTextRangeAttribute),
                   CFGetTypeID(sel) == AXValueGetTypeID() {
                    var range = CFRange()
                    if AXValueGetValue(sel as! AXValue, .cfRange, &range) {
                        info["selection"] = [range.location, range.length]
                    }
                }
                if let frame = bounds(node) {
                    info["bounds"] = [Double(frame.minX), Double(frame.minY), Double(frame.width), Double(frame.height)]
                }
                fields.append(info)
            } else if role == kAXButtonRole, let frame = bounds(node) {
                let title = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
                    .compactMap { attr(node, $0) as? String }
                    .first { !$0.isEmpty } ?? ""
                buttons.append(FoundElement(node: node, role: role, title: title, frame: frame))
            } else if role == kAXStaticTextRole {
                if let t = (attr(node, kAXValueAttribute) as? String) ?? (attr(node, kAXTitleAttribute) as? String) {
                    texts.append(t)
                }
            }
            for child in attr(node, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
                visit(child, depth + 1)
            }
        }
        for win in attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] {
            visit(win, 0)
        }
        log(step, [
            "fields": fields,
            "buttons": buttons.map { ["title": $0.title, "bounds": [$0.frame.minX, $0.frame.minY, $0.frame.width, $0.frame.height]] },
            "texts": texts,
        ])
        return (fields, buttons, texts)
    }

    func clickPoint(_ pt: CGPoint) throws {
        for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            guard let ev = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: pt, mouseButton: .left) else {
                throw ProbeError.eventFailed("mouse \(kind)")
            }
            ev.post(tap: .cghidEventTap)
            pause(0.05)
        }
        pause(0.25)
    }

    func key(_ code: CGKeyCode, flags: CGEventFlags = [], wait: TimeInterval = 0.2) throws {
        for down in [true, false] {
            guard let ev = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
                throw ProbeError.eventFailed("key \(code)")
            }
            ev.flags = flags
            ev.post(tap: .cghidEventTap)
            pause(0.04)
        }
        pause(wait)
    }

    func centerOf(_ boundsArr: [Double]) -> CGPoint {
        CGPoint(x: boundsArr[0] + boundsArr[2] / 2.0, y: boundsArr[1] + boundsArr[3] / 2.0)
    }

    func run() throws {
        try bringFront()
        let oldCursor = CGEvent(source: nil)?.location
        defer {
            if let oldCursor { CGWarpMouseCursorPosition(oldCursor) }
        }

        // Wait for initial AX tree population.
        var initial = scan("initial")
        for _ in 0..<20 where initial.fields.count < 2 || initial.buttons.count < 3 {
            pause(0.2)
            initial = scan("retry")
        }
        guard let search = initial.fields.first(where: { ($0["role"] as? String) == "AXTextField" }),
              let searchBounds = search["bounds"] as? [Double]
        else { throw ProbeError.missingElement("AXTextField (search)") }

        guard let draft = initial.fields.first(where: { ($0["role"] as? String) == "AXTextArea" }),
              let draftBounds = draft["bounds"] as? [Double]
        else { throw ProbeError.missingElement("AXTextArea (draft)") }

        func findButton(_ name: String) throws -> FoundElement {
            guard let btn = initial.buttons.first(where: { $0.title.contains(name) }) else {
                throw ProbeError.missingElement("button \(name)")
            }
            return btn
        }
        let rejectBtn = try findButton("Reject")
        let approveBtn = try findButton("Approve")
        _ = try findButton("Undo")

        // 1. Click single-line search field, verify OS-level AXFocusedUIElement == AXTextField.
        try clickPoint(centerOf(searchBounds))
        _ = queryFocused("search-clicked-focus")
        // Type 'b' (keycode 11)
        try key(11)
        _ = queryFocused("search-typed-focus")
        _ = scan("search-typed-scan")

        // 2. Dead-key IME composition on macOS: Option+E (acute accent dead key, keycode 14) then E (keycode 14) -> 'é'.
        try key(14, flags: .maskAlternate, wait: 0.2)
        _ = scan("search-deadkey-marked")
        try key(14, flags: [], wait: 0.25)
        _ = queryFocused("search-deadkey-committed-focus")
        _ = scan("search-deadkey-committed-scan")

        // 3. Click multiline draft field, verify OS-level AXFocusedUIElement == AXTextArea.
        try clickPoint(centerOf(draftBounds))
        _ = queryFocused("draft-clicked-focus")
        // Type 'b' (11), 'c' (8)
        try key(11)
        try key(8)
        _ = queryFocused("draft-bc-focus")
        _ = scan("draft-bc-scan")

        // 4. Click Reject button, then IMMEDIATELY type 'd' (2) without clicking back!
        try clickPoint(CGPoint(x: rejectBtn.frame.midX, y: rejectBtn.frame.midY))
        _ = queryFocused("after-reject-focus")
        try key(2)
        _ = queryFocused("after-reject-typed-focus")
        _ = scan("after-reject-typed-scan")

        // 5. Click Approve button, modify component file on disk (live reload), then IMMEDIATELY type 'g' (5)!
        try clickPoint(CGPoint(x: approveBtn.frame.midX, y: approveBtn.frame.midY))
        let afterComp = """
        return component {
            build = function(props)
                local p = props or {}
                return ui.column {
                    ui.text { p.title or "" },
                    ui.text { (p.detail or "") .. " (stacked)" },
                }
            end,
        }
        """
        try afterComp.write(toFile: componentPath, atomically: true, encoding: .utf8)
        pause(0.8)
        _ = queryFocused("after-approve-reload-focus")
        try key(5)
        _ = queryFocused("after-approve-typed-focus")
        let afterApprove = scan("after-approve-typed-scan")

        // 6. Re-locate Undo button (layout shifted after stacking), click it, restore component file, then IMMEDIATELY type 'b' (11)!
        guard let liveUndoBtn = afterApprove.buttons.first(where: { $0.title.contains("Undo") }) else {
            throw ProbeError.missingElement("button Undo after approve reload")
        }
        try clickPoint(CGPoint(x: liveUndoBtn.frame.midX, y: liveUndoBtn.frame.midY))
        let beforeComp = """
        return component {
            build = function(props)
                local p = props or {}
                return ui.row {
                    ui.text { p.title or "" },
                    ui.text { p.detail or "" },
                }
            end,
        }
        """
        try beforeComp.write(toFile: componentPath, atomically: true, encoding: .utf8)
        pause(0.6)
        _ = queryFocused("after-undo-reload-focus")
        try key(11)
        _ = queryFocused("after-undo-typed-focus")
        _ = scan("after-undo-typed-scan")
    }
}

guard CommandLine.arguments.count == 3, let pid = Int32(CommandLine.arguments[1]) else {
    fputs("\(ProbeError.usage)\n", stderr)
    exit(2)
}
guard AXIsProcessTrusted(), CGPreflightPostEventAccess() else {
    fputs("\(ProbeError.permissions)\n", stderr)
    exit(2)
}
let probe = Probe(pid, CommandLine.arguments[2])
var code: Int32 = 0
do {
    try probe.run()
} catch {
    probe.log("error", ["message": "\(error)"])
    code = 1
}
let data = try JSONSerialization.data(withJSONObject: probe.rows, options: [.prettyPrinted])
FileHandle.standardOutput.write(data)
FileHandle.standardOutput.write(Data("\n".utf8))
exit(code)

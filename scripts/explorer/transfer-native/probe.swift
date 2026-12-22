    let controls = ["Inbox", "Map legend", "Friday release", "Inspect row", "Stack when narrow",
                    "Reject", "Approve change", "Review undo", "Approve undo"]
    let signs = ["Open Map legend", "Inspecting Friday release", "Rejected", "Applied", "Undone", "09:35"]

    func scan(_ step: String) throws -> [String: CGRect] {
        guard front else { throw Failure.lostFocus }
        var targets = [String: CGRect]()
        var fields = [Row]()
        var seen = Set<String>()
        var remaining = 800
        var witness = "missing"
        func visit(_ node: AXUIElement, _ depth: Int) {
            guard depth < 40, remaining > 0 else { return }
            remaining -= 1
            let role = attr(node, kAXRoleAttribute) as? String ?? ""
            let labels = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
                .compactMap { attr(node, $0) as? String }
            if let frame = bounds(node) {
                if role == "AXButton" {
                    for title in labels {
                        if let part = title.components(separatedBy: " probe:").dropFirst().first,
                           let value = part.split(separator: "#").first {
                            witness = String(value)
                        }
                    }
                    for name in controls where labels.contains(where: { $0.contains(name) }) {
                        targets[name] = frame
                    }
                }
                if role == "AXStaticText" {
                    for name in signs where labels.contains(name) { seen.insert(name) }
                }
                if ["AXTextField", "AXTextArea"].contains(role) {
                    let name = frame.minX > 400 ? "request" : frame.height > 35 ? "draft" : "filter"
                    targets[name] = frame
                    var field: Row = ["name": name, "role": role]
                    field["focused"] = attr(node, kAXFocusedAttribute) as? Bool
                    if let text = attr(node, kAXValueAttribute) as? String {
                        field["value"] = text.count <= 24 && text.allSatisfy({ "bcdfghか仮な名êe^".contains($0) })
                            ? text : "other"
                    }
                    if let value = attr(node, kAXSelectedTextRangeAttribute),
                       CFGetTypeID(value) == AXValueGetTypeID() {
                        var range = CFRange()
                        if AXValueGetValue(value as! AXValue, .cfRange, &range) {
                            field["range"] = [range.location, range.length]
                        }
                    }
                    fields.append(field)
                }
            }
            for child in attr(node, kAXChildrenAttribute) as? [AXUIElement] ?? [] { visit(child, depth + 1) }
        }
        for window in attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] { visit(window, 0) }
        log(step, ["witness": witness, "targets": targets.mapValues { [$0.minX, $0.minY, $0.width, $0.height] },
                   "fields": fields, "signs": seen.sorted()])
        try focusSources(step + "-focus")
        return targets
    }

    func run() throws {
        guard front, supported(), let old = CGEvent(source: nil)?.location else { throw Failure.lostFocus }
        defer { log("restore-pointer", ["status": CGWarpMouseCursorPosition(old).rawValue]) }
        var targets = try scan("start")
        if targets["Inbox"] == nil { pause(1); targets = try scan("ready") }
        var draftPoint: CGPoint?
        func click(_ name: String, _ step: String) throws {
            let point: CGPoint
            if name == "draft", let frame = targets[name] {
                point = CGPoint(x: frame.maxX - 20, y: frame.minY + 8)
            } else if name == "draft", let fallback = draftPoint {
                log("geometric-draft")
                point = fallback
            } else if let frame = targets[name] {
                point = CGPoint(x: frame.midX, y: frame.midY)
            } else { throw Failure.missingButtons }
            guard CGDisplayBounds(CGMainDisplayID()).contains(point) else { throw Failure.invalidPoint }
            log("click", ["name": name])
            try tap(point)
            pause(0.6)
            targets = try scan(step)
        }
        func typeKey(_ code: CGKeyCode, _ step: String) throws {
            try key(code, "key-" + step, 0.35)
            targets = try scan(step)
        }
        try click("Inbox", "inbox")
        try click("Map legend", "opened")
        if let row = targets["Map legend"], let stack = targets["Stack when narrow"] {
            draftPoint = CGPoint(x: row.maxX - 48, y: stack.midY)
        }
        try click("draft", "clicked")
        try typeKey(11, "b")
        try click("Inspect row", "armed")
        try click("Friday release", "picked")
        try click("Stack when narrow", "preview")
        try click("draft", "preview-focus")
        let mode = ProcessInfo.processInfo.environment["MODE"]
        if mode == "mark" || mode == "control" {
            try typeKey(9, "mark")
            try typeKey(9, "replace")
            if mode == "control" { try typeKey(9, "commit") }
        } else {
            try typeKey(8, "c")
        }
        try click("Reject", "rejected")
        if mode == "mark" { try typeKey(9, "commit") }
        try typeKey(2, "d")
        try click("draft", "resume")
        try typeKey(3, "f")
        try click("Stack when narrow", "fresh")
        try click("Approve change", "applied")
        try typeKey(5, "g")
        try click("draft", "resume-apply")
        try typeKey(4, "h")
        try click("Review undo", "inverse")
        try click("Approve undo", "undone")
        try typeKey(11, "after-undo")
        try click("draft", "resume-undo")
        try typeKey(123, "left")
        try typeKey(51, "delete")
        try typeKey(8, "end")
        if mode == "control", current() == "com.apple.keylayout.French" {
            try typeKey(33, "accent")
            try typeKey(14, "combined")
        }
    }
}

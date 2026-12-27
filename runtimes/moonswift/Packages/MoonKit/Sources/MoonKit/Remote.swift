import Foundation

/// A window drawn elsewhere: another computer runs its Luau and sends the
/// tree, and this draws it with the system's own controls. Nothing here runs
/// Luau, and what a control sends is only the name the tree gave it
/// (`{ act = "..." }`), which means something only over there.
extension Workspace {
    /// A workspace that shows what it is sent. `act` hears what the person
    /// does: a control's name, and what they typed or chose. It returns
    /// whether it could send it; until `heardAnswer()` says the computer is done
    /// with each, a field keeps what is typed over what the computer drew.
    public convenience init(remote act: @escaping (_ act: String, _ value: LuauValue?) -> Bool) {
        let nowhere = URL(filePath: "/dev/null", directoryHint: .isDirectory)
        self.init(folders: Folders(builtin: nowhere, user: nil))
        remote = { message in
            guard let name = message["act"]?.string else { return false }
            return act(name, message["value"])
        }
    }

    /// Shows a tree, as `Workspace::remote_view` in Moonframe wrote it.
    public func show(remote tree: Data) throws {
        let node = Node(try LuauValue(json: tree))
        show(node, of: Self.shell)
    }

    /// The computer is done with the oldest act sent, and its views were shown.
    public func heardAnswer() { hear() }

    /// The connection is lost: what was sent may never be answered, and the
    /// next view is what the computer has.
    public func lostAnswers() { hear(all: true) }

    /// Takes the look that goes with it (`Workspace::remote_styles`).
    public func style(remote styles: Data) throws {
        let value = try LuauValue(json: styles)
        var rules: [String: LuauValue] = [:]
        if case .table(_, let fields)? = value["rules"] { rules = fields }
        adopt(Stylesheet(value["sheet"], components: rules))
    }
}

extension LuauValue {
    /// JSON as `conformance/README.md` writes a tree: `children` is the list
    /// part of an object. Null, which Luau's tables can't hold, is left out.
    public nonisolated init(json data: Data) throws {
        let json = try JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
        self = Self.read(json) ?? .emptyTable
    }

    /// The way back, for `JSONSerialization`: what a control typed or chose. A
    /// table with fields is an object, any other a list.
    public nonisolated var json: Any {
        switch self {
        case .bool(let value): value
        case .number(let value): value
        case .string(let value): value
        case .table(let items, let fields):
            fields.isEmpty ? items.map(\.json) as Any : fields.mapValues(\.json) as Any
        }
    }

    private nonisolated static func read(_ json: Any) -> LuauValue? {
        switch json {
        case is NSNull: return nil
        case let text as String: return .string(text)
        case let number as NSNumber:
            // `true` is an NSNumber too.
            return CFGetTypeID(number) == CFBooleanGetTypeID() ? .bool(number.boolValue) : .number(number.doubleValue)
        case let items as [Any]: return .table(array: items.compactMap(read), fields: [:])
        case var fields as [String: Any]:
            let children = fields.removeValue(forKey: "children") as? [Any] ?? []
            return .table(array: children.compactMap(read), fields: fields.compactMapValues(read))
        default: return nil
        }
    }
}

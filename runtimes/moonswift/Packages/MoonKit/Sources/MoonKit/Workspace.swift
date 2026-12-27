import Foundation
import Observation

/// What went wrong in a file. The window keeps the last good view meanwhile.
public struct Problem: Equatable, Sendable, Identifiable {
    public let file: String
    public let message: String
    public var id: String { file }
}

/// What one mod drew. Each mod has its own, so a change redraws only the
/// views that show that mod, not the whole window.
@Observable
public final class Drawing {
    public internal(set) var tree: Node?
    /// Goes up whenever the mod's state or data may have changed: what its
    /// lazy views (rows, screens) drew before is stale then.
    public internal(set) var generation = 0

    init() {}
}

/// The whole app: every module, the trees they drew and the stylesheet.
/// `reload` swaps in what changed on disk with each mod's state kept, and a
/// module that fails to load leaves the running one, and its view, in place.
@Observable
public final class Workspace {
    public nonisolated static let shell = "shell"
    private static let styleFile = "style.luau"
    /// Messages one send may set off, which stops two mods ping-ponging.
    nonisolated static let maxMessages = 1000

    /// Every mod's tree. Reading this follows all of them: a view should
    /// read `drawing(of:)` instead.
    public var trees: [String: Node] { drawings.compactMapValues(\.tree) }
    /// The mods running, which regions follow.
    public private(set) var names: Set<String> = []
    /// Goes up with every redraw, for animations.
    public private(set) var revision = 0
    public private(set) var stylesheet = Stylesheet()
    public internal(set) var problems: [String: Problem] = [:]
    /// Reloads that changed something, and how long the last one took.
    public private(set) var reloads = 0
    public private(set) var lastReload: Duration = .zero
    public private(set) var logs: [String] = []
    /// What each mod draws as a placeholder, by file: a component that is
    /// missing, an element MoonSwift has no view for yet. Each is logged once
    /// as it first appears; `moon check` lists them.
    public private(set) var warnings: [String: [String]] = [:]

    public let folders: Folders
    public var context = AppContext() {
        didSet {
            guard context != oldValue else { return }
            renderContextChanged(from: oldValue, to: context)
        }
    }

    /// Answers what a mod sends to `app:<what>`: returns whether the app
    /// takes it. The mod's name comes with it.
    @ObservationIgnored public var answer: ((_ what: String, _ message: LuauValue, _ mod: String) -> Bool)?

    @ObservationIgnored private let limits: Limits
    @ObservationIgnored private let dialect: Dialect?
    @ObservationIgnored private var modules: [String: Module] = [:] {
        didSet {
            let running = Set(modules.keys)
            if running != names { names = running }
        }
    }
    @ObservationIgnored private var drawings: [String: Drawing] = [:]
    /// Lazy views drawn this generation, per mod, bounded by LRU so long
    /// scrolls stay flat in memory.
    @ObservationIgnored private var parts: [String: PartCache] = [:]
    @ObservationIgnored var providers: [String: ProviderSlot] = [:]
    /// Each topic's last value, which a mod hears as it loads.
    @ObservationIgnored private(set) var topics: [String: LuauValue] = [:]
    /// The providers and context keys each mod's view read last.
    @ObservationIgnored private var reads: [String: Set<String>] = [:]
    @ObservationIgnored private var modSheets: [String: ModSheet] = [:]
    /// What was last tried per file, so a broken file is not retried until
    /// it changes.
    @ObservationIgnored private var attempted: [String: String] = [:]
    /// The component closure each mod was last loaded with.
    @ObservationIgnored private var modComponents: [String: [Component]] = [:]
    /// Active deferral counts per mod (scrolling or off-screen). While > 0,
    /// provider publishes mark the mod dirty instead of re-rendering mid-scroll.
    @ObservationIgnored private var deferredCounts: [String: Int] = [:]
    @ObservationIgnored private var deferredRenders: Set<String> = []
    @ObservationIgnored private var deferredTopics: [String: [String: LuauValue]] = [:]
    @ObservationIgnored private var queue: [Queued] = []
    @ObservationIgnored private var draining = false

    /// What the app is answering in `answer`: the message a mod was sent,
    /// nil while it starts. Two sends with the same `number` come from one
    /// message.
    public struct Cause: Equatable, Sendable {
        public let message: LuauValue?
        public let number: Int
    }

    @ObservationIgnored public private(set) var cause = Cause(message: nil, number: 0)
    @ObservationIgnored private var answered = 0

    /// Hears what the person does, when the tree comes from elsewhere
    /// (`init(remote:)`): nothing runs here. Returns whether it was sent,
    /// and so will be answered.
    @ObservationIgnored var remote: ((LuauValue) -> Bool)?

    /// The program run off the main thread, if this is one.
    @ObservationIgnored private let runner: ProgramRunner?
    @ObservationIgnored private var backgroundStyles: LuauValue?
    @ObservationIgnored private var running: Task<Void, Never>?
    @ObservationIgnored private var jobs: AsyncStream<ProgramRunner.Job>.Continuation?
    /// Jobs a background program has not answered yet.
    private var waiting = 0
    /// Whether a background program still has messages to answer.
    public var isAnswering: Bool { waiting > 0 }
    /// Goes up each time a background program has answered everything it was
    /// sent: what it drew is then what its controls show.
    public private(set) var settled = 0
    /// Hears how long a background program ran for each message, before
    /// `answer` hears what it sent.
    @ObservationIgnored public var ran: ((Cause, Duration) -> Void)?

    public convenience init(folders: Folders, limits: Limits = Limits(), dialect: Dialect? = nil) {
        self.init(folders: folders, limits: limits, dialect: dialect, runner: nil)
    }

    init(folders: Folders, limits: Limits, dialect: Dialect?, runner: ProgramRunner?) {
        self.folders = folders
        self.limits = limits
        self.dialect = dialect
        self.runner = runner
    }

    isolated deinit { running?.cancel() }

    // MARK: Reading

    /// Mods placed in `region`, in order.
    public func mods(in region: String) -> [String] {
        _ = names
        return modules.values.filter { $0.region == region }
            .sorted { ($0.order, $0.name) < ($1.order, $1.name) }
            .map(\.name)
    }

    /// The file a mod runs from, relative to the app folder.
    public func file(of mod: String) -> String {
        mod == Self.shell ? "main.luau" : "mods/\(mod)/main.luau"
    }

    public func problem(of mod: String) -> Problem? {
        problems[file(of: mod)]
    }

    /// Bytes `mod`'s VM holds, state and code.
    public func memory(of mod: String) -> Int? {
        modules[mod]?.memory
    }

    /// What `mod` drew, to observe it alone.
    public func drawing(of mod: String) -> Drawing {
        if let drawing = drawings[mod] { return drawing }
        let drawing = Drawing()
        drawings[mod] = drawing
        return drawing
    }

    /// What the `function`-th function of the mod's tree draws for `key`,
    /// such as a list's `row(i)`: drawn on first ask in each generation,
    /// then kept (bounded LRU). One that fails draws as a warning mark.
    public func part(_ function: Int, key: LuauValue, of mod: String) -> Node {
        let generation = drawing(of: mod).generation
        let id = PartKey(function: function, key: key)
        if let cache = parts[mod], cache.generation == generation, let node = cache.get(id) {
            return node
        }
        guard let module = modules[mod] else { return .invalid("no mod named \(mod)") }
        var node: Node
        do throws(LuauError) {
            sync(module)
            node = try module.call(function, with: key)
            let readKeys = try module.read()
            if !readKeys.isEmpty { reads[mod, default: []].formUnion(readKeys) }
            // SwiftUI asks for rows while it draws: note them after.
            if node.hasGaps {
                let gaps = node.gaps
                if !gaps.isEmpty { Task { @MainActor in self.warn(gaps, in: mod) } }
            }
        } catch {
            node = .invalid(error.message)
        }
        let cache: PartCache
        if let existing = parts[mod], existing.generation == generation {
            cache = existing
        } else {
            cache = PartCache(generation: generation)
            parts[mod] = cache
        }
        cache.set(id, node)
        return node
    }

    // MARK: Reloading

    /// Brings the app in line with the folders. Cheap when nothing changed.
    public func reload() {
        if let runner {
            start(runner)
            return
        }
        let clock = ContinuousClock()
        let start = clock.now
        // Resolve only the components actually referenced by mods or style.luau,
        // rather than reading all ~200 bundled library files on every open.
        var componentCache: [String: Component?] = [:]
        var changed = false
        var loaded: [String] = []
        let names = [Self.shell] + folders.names(in: "mods", includeLibrary: false).filter { $0 != Self.shell }
        var allUsed: [String: Component] = [:]
        for name in names {
            let file = file(of: name)
            guard let source = folders.read(file) else { continue }
            let needed = closure(of: source, cache: &componentCache)
            for comp in needed { allUsed[comp.name] = comp }
            let stale = attempted[file] != source || modComponents[name] != needed
            guard stale else { continue }
            attempted[file] = source
            modComponents[name] = needed
            changed = true
            if load(name: name, file: file, source: source, components: needed) { loaded.append(name) }
        }
        // Files tried before that are gone, including ones that never loaded.
        for file in attempted.keys where file != Self.styleFile && folders.read(file) == nil {
            let name = file == "main.luau" ? Self.shell : file.split(separator: "/")[1].description
            modules[name] = nil
            reads[name] = nil
            modComponents[name] = nil
            drawings[name]?.tree = nil
            parts[name] = nil
            problems[file] = nil
            warnings[file] = nil
            attempted[file] = nil
            changed = true
        }
        // Every component a mod uses brings its `styles`, under the mods'
        // and the stylesheet's, as in Moonframe.
        let usedList = allUsed.values.sorted { $0.name < $1.name }
        let stylesChanged = usedList != lastUsedComponents
        if stylesChanged {
            lastUsedComponents = usedList
            componentStyles = usedList.isEmpty ? [:] : componentRules(usedList)
        }
        changed = reloadStyle(componentCache: &componentCache, force: stylesChanged) || changed
        started(loaded)
        if changed {
            reloads += 1
            lastReload = clock.now - start
        }
    }

    @ObservationIgnored private var lastUsedComponents: [Component] = []
    @ObservationIgnored private var styleComponents: [Component] = []
    @ObservationIgnored private var componentStyles: [String: LuauValue] = [:]

    /// Each component's `styles`, merged in name order.
    private func componentRules(_ components: [Component]) -> [String: LuauValue] {
        var rules: [String: LuauValue] = [:]
        for (_, styles) in Module.styles(of: components, limits: limits, log: logger(for: "components")) {
            guard case .table(_, let fields) = styles else { continue }
            rules.merge(fields) { kept, _ in kept }
        }
        return rules
    }

    /// The components `source` uses, and those they use, loaded lazily on demand.
    private func closure(of source: String, cache: inout [String: Component?]) -> [Component] {
        var pending = Self.uses(in: source)
        guard !pending.isEmpty else { return [] }
        var needed: [String: Component] = [:]
        while let name = pending.popLast() {
            guard needed[name] == nil else { continue }
            let loaded: Component?
            if let cached = cache[name] {
                loaded = cached
            } else {
                loaded = component("\(name).luau")
                cache[name] = loaded
            }
            guard let comp = loaded else { continue }
            needed[name] = comp
            let nested = Self.uses(in: comp.source)
            if !nested.isEmpty { pending += nested }
        }
        return needed.values.sorted { $0.name < $1.name }
    }

    /// The components `source` uses, and those they use: only these are
    /// compiled into its VM, of the hundreds the library has. Found by
    /// `use "name"` in the text, so a name only known at run time (a tab
    /// bar's kinds) draws as missing, with a warning.
    static func closure(of source: String, in components: [Component]) -> [Component] {
        var pending = uses(in: source)
        guard !pending.isEmpty else { return [] }
        let byName = Dictionary(components.map { ($0.name, $0) }, uniquingKeysWith: { _, last in last })
        var needed: [String: Component] = [:]
        while let name = pending.popLast() {
            guard needed[name] == nil, let component = byName[name] else { continue }
            needed[name] = component
            pending += uses(in: component.source)
        }
        return needed.values.sorted { $0.name < $1.name }
    }

    /// Fast UTF-8 byte scanner for `\buse\s*\(?\s*["']([A-Za-z0-9_-]+)["']`.
    /// Avoids Swift Regex overhead and copies on startup.
    private static func uses(in source: String) -> [String] {
        func scan(_ bytes: UnsafeBufferPointer<UInt8>) -> [String] {
            let n = bytes.count
            guard n >= 6 else { return [] }
            var found: [String] = []
            var i = 0
            func isIdent(_ b: UInt8) -> Bool {
                (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) || (b >= 0x30 && b <= 0x39) || b == 0x5F
            }
            func isCompChar(_ b: UInt8) -> Bool { isIdent(b) || b == 0x2D }
            func isSpace(_ b: UInt8) -> Bool { b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D }
            while i + 5 < n {
                if bytes[i] == 0x75 && bytes[i + 1] == 0x73 && bytes[i + 2] == 0x65 {
                    let prevOk = i == 0 || !isIdent(bytes[i - 1])
                    var j = i + 3
                    if prevOk && j < n && !isIdent(bytes[j]) {
                        while j < n && isSpace(bytes[j]) { j += 1 }
                        if j < n && bytes[j] == 0x28 { // '('
                            j += 1
                            while j < n && isSpace(bytes[j]) { j += 1 }
                        }
                        if j < n && (bytes[j] == 0x22 || bytes[j] == 0x27) { // '"' or '\''
                            let quote = bytes[j]
                            j += 1
                            let start = j
                            while j < n && isCompChar(bytes[j]) { j += 1 }
                            if j > start && j < n && bytes[j] == quote {
                                found.append(String(decoding: bytes[start..<j], as: UTF8.self))
                                i = j + 1
                                continue
                            }
                        }
                    }
                }
                i += 1
            }
            return found
        }
        var copy = source
        return copy.withUTF8(scan)
    }

    private func component(_ entry: String) -> Component? {
        guard entry.hasSuffix(".luau") else { return nil }
        let file = "components/\(entry)"
        guard let url = folders.locate(file) else { return nil }
        // The library is in the app's bundle and never changes: read it once.
        if let library = folders.library, url.path.hasPrefix(library.path) {
            if let kept = Self.library[url] { return kept }
            let read = (try? String(contentsOf: url, encoding: .utf8))
                .map { Component(name: String(entry.dropLast(5)), file: file, source: $0) }
            Self.library[url] = read
            return read
        }
        return (try? String(contentsOf: url, encoding: .utf8)).map { Component(name: String(entry.dropLast(5)), file: file, source: $0) }
    }

    private static var library: [URL: Component] = [:]

    /// True if it loaded, and replaced what ran before.
    private func load(name: String, file: String, source: String, components: [Component]) -> Bool {
        do throws(LuauError) {
            let running = modules[name]
            let module = try Module(
                name: name, file: file, source: source, previous: try running?.snapshot(),
                components: components, limits: limits, dialect: dialect, log: logger(for: name)
            )
            sync(module)
            let tree = try module.view(context.value)
            reads[name] = try module.read()
            modules[name] = module
            show(tree, of: name)
            problems[file] = nil
            return true
        } catch {
            problems[file] = Problem(file: file, message: error.message)
            return false
        }
    }

    /// Mods that just loaded hear their topics' current values, then what
    /// each `init` sent goes out.
    private func started(_ names: [String]) {
        var first: [Queued] = []
        for name in names {
            guard let module = modules[name] else { continue }
            for topic in topics.keys.sorted() where module.subscribes(to: topic) {
                first.append(Queued(send: Send(to: name, message: Self.event(topic, topics[topic])), from: nil, host: true))
            }
        }
        for name in names {
            first += modules[name]?.takePending().map { Queued(send: $0, from: name) } ?? []
        }
        guard !first.isEmpty else { return }
        queue += first
        drain()
    }

    static func event(_ topic: String, _ value: LuauValue?) -> LuauValue {
        var fields: [String: LuauValue] = ["topic": .string(topic)]
        fields["value"] = value
        return .fields(fields)
    }

    /// True if the stylesheet was looked at again.
    private func reloadStyle(componentCache: inout [String: Component?], force: Bool) -> Bool {
        let file = Self.styleFile
        let source = folders.read(file) ?? ""
        let needed = source.isEmpty ? [] : closure(of: source, cache: &componentCache)
        guard attempted[file] != source || styleComponents != needed || force else { return false }
        attempted[file] = source
        styleComponents = needed
        guard !source.isEmpty else {
            let next = Stylesheet(nil, components: componentStyles)
            if stylesheet != next { stylesheet = next }
            problems[file] = nil
            return true
        }
        do throws(LuauError) {
            let sheet = try Module.evaluate(
                file: file, source: source, components: needed, limits: limits,
                log: logger(for: "style")
            )
            stylesheet = Stylesheet(sheet, components: componentStyles)
            problems[file] = nil
        } catch {
            problems[file] = Problem(file: file, message: error.message)
        }
        return true
    }

    private func logger(for name: String) -> (String) -> Void {
        { [weak self] line in
            self?.logs.append("[\(name)] \(line)")
            if let logs = self?.logs, logs.count > 200 { self?.logs.removeFirst(logs.count - 200) }
        }
    }

    // MARK: Messages

    /// Delivers `message` to the mod `to`, or to whoever subscribes to
    /// `topic:<name>`, and everything that sets off, then redraws.
    public func send(_ message: LuauValue, to: String) {
        send(message, to: to, from: nil)
    }

    func send(_ message: LuauValue, to: String, from: String?) {
        if let remote {
            if remote(message) { waiting += 1 }
            return
        }
        if runner != nil {
            if to == Self.shell { post(.update(message)) }
            return
        }
        // Only a provider, Swift the app links, may speak for providers.
        queue.append(Queued(send: Send(to: to, message: message), from: from, host: from?.hasPrefix("provider:") == true))
        drain()
    }

    private func drain() {
        guard !draining else { return }
        draining = true
        defer { draining = false }

        var delivered = 0
        var touched: Set<String> = []
        while !queue.isEmpty {
            let next = queue.removeFirst()
            delivered += 1
            if delivered > Self.maxMessages {
                problems["messages"] = Problem(file: "messages", message: "too many messages at once; do two mods answer each other?")
                queue.removeAll()
                break
            }
            if next.send.to.hasPrefix("provider:") {
                deliverToProvider(next)
                continue
            }
            if next.send.to.hasPrefix("app:") {
                let what = String(next.send.to.dropFirst("app:".count))
                cause = Cause(message: next.cause, number: next.number)
                if let from = next.from, answer?(what, next.send.message, from) == true { continue }
                let file = next.from.map(file(of:)) ?? "messages"
                problems[file] = Problem(file: file, message: "this app answers no \(next.send.to)")
                continue
            }
            for (name, message) in recipients(of: next) {
                deliver(message, to: name)
                touched.insert(name)
            }
        }
        for name in touched { render(name) }
    }

    private func recipients(of queued: Queued) -> [(String, LuauValue)] {
        let send = queued.send
        // `provider/` is the providers' and `app/` the app's: no mod's to
        // publish, nor to forge as a topic event sent straight to a mod.
        let topic = send.to.hasPrefix("topic:") ? String(send.to.dropFirst("topic:".count)) : send.message["topic"]?.string
        if !queued.host, let topic, Self.reserved(topic) {
            let file = queued.from.map(file(of:)) ?? "messages"
            problems[file] = Problem(file: file, message: "topic \(topic) is not a mod's to publish")
            return []
        }
        guard send.to.hasPrefix("topic:"), let topic else { return [(send.to, send.message)] }
        topics[topic] = send.message
        return subscribers(of: topic, value: send.message)
    }

    private static func reserved(_ topic: String) -> Bool {
        topic.hasPrefix("provider/") || topic.hasPrefix("app/")
    }

    private func subscribers(of topic: String, value: LuauValue) -> [(String, LuauValue)] {
        let event = Self.event(topic, value)
        return modules.values.filter { $0.subscribes(to: topic) }.sorted { $0.name < $1.name }.map { ($0.name, event) }
    }

    private func deliver(_ message: LuauValue, to name: String) {
        guard let module = modules[name] else { return }
        answered += 1
        let number = answered
        do throws(LuauError) {
            queue += try module.update(message).map { Queued(send: $0, from: name, cause: message, number: number) }
            problems[module.file] = nil
        } catch {
            problems[module.file] = Problem(file: module.file, message: error.message)
        }
    }

    func render(_ name: String) {
        guard let module = modules[name] else { return }
        do throws(LuauError) {
            sync(module)
            let tree = try module.view(context.value)
            reads[name] = try module.read()
            show(tree, of: name)
        } catch {
            problems[module.file] = Problem(file: module.file, message: error.message)
        }
    }

    /// Puts up a mod's new tree, and marks its lazy views stale.
    func show(_ tree: Node, of name: String) {
        let drawing = drawing(of: name)
        drawing.generation += 1
        if drawing.tree != tree {
            drawing.tree = tree
            if tree.hasGaps { warn(tree.gaps, in: name) }
        }
        revision += 1
    }

    /// Draws with `sheet`, which came from elsewhere.
    func adopt(_ sheet: Stylesheet) {
        if stylesheet != sheet { stylesheet = sheet }
    }

    /// Notes and logs what a mod draws as a placeholder, each once.
    private func warn(_ gaps: [String], in name: String) {
        let file = file(of: name)
        let known = warnings[file] ?? []
        let new = gaps.filter { !known.contains($0) }
        guard !new.isEmpty else { return }
        warnings[file] = known + new
        let log = logger(for: name)
        for gap in new { log("warning: \(gap)") }
    }

    private func renderContextChanged(from old: AppContext, to new: AppContext) {
        if runner != nil {
            post(.draw)
            return
        }
        var changed: Set<String> = []
        if old.width != new.width || old.height != new.height { changed.insert("window") }
        if old.dark != new.dark {
            changed.insert("dark")
            changed.insert("appearance")
        }
        if old.phase != new.phase { changed.insert("phase") }
        guard !changed.isEmpty else { return }
        for name in modules.keys {
            guard let read = reads[name], !read.isDisjoint(with: changed) else { continue }
            if isDeferred(name) {
                deferredRenders.insert(name)
            } else {
                render(name)
            }
        }
    }

    /// Defers provider-driven and context-driven re-renders of `mod` while it
    /// is actively scrolling or off-screen. Explicit user `send` calls still
    /// render immediately. Balanced with `endDeferring(mod:)`.
    public func beginDeferring(mod: String) {
        deferredCounts[mod, default: 0] += 1
    }

    /// Ends one deferral for `mod`; once none remain, flushes any pending
    /// provider updates in a single coalesced render.
    public func endDeferring(mod: String) {
        guard let count = deferredCounts[mod], count > 0 else { return }
        if count == 1 {
            deferredCounts[mod] = nil
            flushDeferred(mod)
        } else {
            deferredCounts[mod] = count - 1
        }
    }

    private func isDeferred(_ mod: String) -> Bool {
        (deferredCounts[mod] ?? 0) > 0
    }

    private func flushDeferred(_ mod: String) {
        let hadRender = deferredRenders.remove(mod) != nil
        let pending = deferredTopics.removeValue(forKey: mod)
        var rendered = false
        if let pending, !pending.isEmpty {
            for topic in pending.keys.sorted() {
                if let value = pending[topic] {
                    queue.append(Queued(send: Send(to: mod, message: Self.event(topic, value)), from: nil, host: true))
                }
            }
            drain()
            rendered = true
        }
        if hadRender && !rendered {
            render(mod)
        }
    }

    /// Brings the provider data a module's VM holds up to date, copying
    /// only what was published since it last looked.
    private func sync(_ module: Module) {
        for (name, slot) in providers where module.versions[name] != slot.version {
            module.setData(name, slot.value, version: slot.version)
        }
    }

    /// A provider published: the mods whose views read it draw again, and
    /// those subscribed to `provider/<name>` hear it. Mods currently deferred
    /// (scrolling or off-screen) coalesce updates until they settle or appear.
    func providerChanged(_ name: String) {
        let topic = "provider/\(name)"
        if let value = providers[name]?.value {
            var immediate: [Queued] = []
            for (subscriber, message) in subscribers(of: topic, value: value) {
                if isDeferred(subscriber) {
                    deferredTopics[subscriber, default: [:]][topic] = value
                } else {
                    immediate.append(Queued(send: Send(to: subscriber, message: message), from: nil, host: true))
                }
            }
            if !immediate.isEmpty {
                queue += immediate
                drain()
            }
        }
        for module in modules.values where reads[module.name]?.contains(name) == true {
            if isDeferred(module.name) {
                deferredRenders.insert(module.name)
            } else {
                render(module.name)
            }
        }
    }

    // MARK: In the background

    /// Loads the program once, and from then on answers one job at a time.
    private func start(_ runner: ProgramRunner) {
        guard running == nil else { return }
        var components: [String: Component?] = [:]
        _ = reloadStyle(componentCache: &components, force: false)
        let (stream, jobs) = AsyncStream.makeStream(of: ProgramRunner.Job.self, bufferingPolicy: .bufferingOldest(Self.maxWaiting))
        self.jobs = jobs
        running = Task { [weak self] in
            for await job in stream {
                guard let context = self?.context.value else { return }
                let outcome = await runner.run(job, context: context)
                guard !Task.isCancelled else { return }
                self?.take(outcome, of: job)
            }
        }
        post(.load)
    }

    /// Stops a background program for good, whatever it still had to answer.
    /// The call it is in runs to its end or its limit, unheard.
    public func stop() {
        running?.cancel()
        jobs?.finish()
        jobs = nil
        waiting = 0
        settled += 1
    }

    /// Messages a background program may fall behind by; more are dropped.
    private static let maxWaiting = 64

    private func post(_ job: ProgramRunner.Job) {
        guard case .enqueued? = jobs?.yield(job) else { return }
        waiting += 1
    }

    /// The oldest message sent elsewhere was answered, or with `all`, none
    /// will be any more.
    func hear(all: Bool = false) {
        guard waiting > 0 else { return }
        waiting = all ? 0 : waiting - 1
        if waiting == 0 { settled += 1 }
    }

    private func take(_ outcome: ProgramRunner.Outcome, of job: ProgramRunner.Job) {
        waiting -= 1
        let file = file(of: Self.shell)
        // A context change after a failed load has no module to redraw.
        if let error = outcome.error {
            problems[file] = Problem(file: file, message: error)
        } else if outcome.tree != nil {
            problems[file] = nil
        }
        if case .load = job, let styles = outcome.styles {
            backgroundStyles = styles
            modSheets[Self.shell] = nil
        }
        if let tree = outcome.tree { show(tree, of: Self.shell) }
        if waiting == 0 { settled += 1 }
        var message: LuauValue?
        if case let .update(sent) = job { message = sent }
        answered += 1
        cause = Cause(message: message, number: answered)
        ran?(cause, outcome.worked)
        for send in outcome.sends {
            // An answer, or `ran`, may have stopped it.
            guard jobs != nil else { return }
            let what = send.to.hasPrefix("app:") ? String(send.to.dropFirst("app:".count)) : nil
            if let what, answer?(what, send.message, Self.shell) == true { continue }
            problems[file] = Problem(file: file, message: "this app answers no \(send.to)")
        }
    }

    // MARK: Conformance

    /// The tree `mod`'s view returns now, as data, its functions kept as
    /// `{ __function = n }`.
    func rawView(of mod: String) throws(LuauError) -> LuauValue? {
        guard let module = modules[mod] else { throw LuauError("no mod named \(mod)") }
        sync(module)
        return try module.rawView(context.value)
    }

    /// What the `function`-th function of `mod`'s last raw view returns.
    func rawCall(_ function: Int, with argument: LuauValue, of mod: String) throws(LuauError) -> LuauValue? {
        guard let module = modules[mod] else { throw LuauError("no mod named \(mod)") }
        return try module.rawCall(function, with: argument)
    }

    /// The stylesheet for what `mod` draws: `style.luau` with the mod's own
    /// `styles` under it.
    public func stylesheet(for mod: String) -> Stylesheet {
        let sheet = stylesheet
        let styles = modules[mod]?.styles ?? (mod == Self.shell ? backgroundStyles : nil)
        guard let styles else { return sheet }
        if let kept = modSheets[mod], kept.base == sheet, kept.styles == styles { return kept.sheet }
        let merged = sheet.with(styles: styles)
        modSheets[mod] = ModSheet(base: sheet, styles: styles, sheet: merged)
        return merged
    }
}

/// A lazy view of a mod: the function in its tree, and the key.
struct PartKey: Hashable {
    let function: Int
    let key: LuauValue
}

/// Bounded O(1) LRU cache for a mod's lazy `part()` nodes within one generation.
/// Caps memory during long scrolls while keeping visible + prefetch rows hot.
final class PartCache {
    static let capacity = 128

    private struct Entry {
        var key: PartKey
        var node: Node
        var prev: Int
        var next: Int
    }

    let generation: Int
    private var entries: [Entry] = []
    private var indexByKey: [PartKey: Int] = [:]
    private var head = -1 // Most recently used
    private var tail = -1 // Least recently used

    init(generation: Int) {
        self.generation = generation
    }

    func get(_ key: PartKey) -> Node? {
        guard let idx = indexByKey[key] else { return nil }
        moveToFront(idx)
        return entries[idx].node
    }

    func set(_ key: PartKey, _ node: Node) {
        if let idx = indexByKey[key] {
            entries[idx].node = node
            moveToFront(idx)
            return
        }
        if entries.count < Self.capacity {
            let idx = entries.count
            entries.append(Entry(key: key, node: node, prev: -1, next: head))
            if head != -1 { entries[head].prev = idx } else { tail = idx }
            head = idx
            indexByKey[key] = idx
        } else {
            // Evict least recently used (tail) and reuse its slot in-place.
            let idx = tail
            indexByKey.removeValue(forKey: entries[idx].key)
            entries[idx].key = key
            entries[idx].node = node
            indexByKey[key] = idx
            moveToFront(idx)
        }
    }

    private func moveToFront(_ idx: Int) {
        guard idx != head else { return }
        let prev = entries[idx].prev
        let next = entries[idx].next
        if prev != -1 { entries[prev].next = next }
        if next != -1 { entries[next].prev = prev } else { tail = prev }
        entries[idx].prev = -1
        entries[idx].next = head
        if head != -1 { entries[head].prev = idx } else { tail = idx }
        head = idx
    }
}

/// A mod's stylesheet, and what it was made from.
struct ModSheet {
    let base: Stylesheet
    let styles: LuauValue
    let sheet: Stylesheet
}

/// A send waiting to go, and the mod that sent it, if any.
struct Queued {
    let send: Send
    let from: String?
    /// Made by the host itself, as a topic's replay or a provider's
    /// publish, rather than by a mod or a control a mod drew: only these
    /// may carry a `provider/` or `app/` topic.
    var host = false
    /// The message its sender was answering, and which one that was.
    var cause: LuauValue?
    var number = 0
}

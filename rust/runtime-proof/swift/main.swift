import Foundation
import Loom3D
import LoomBenchScenes
import LoomGalleryDemos
import LoomCompiler
@_spi(LoomTools) @_spi(PixelProof) import LoomCore
import LoomNavigation
@_spi(LoomDesktop) import LoomTools
import LoomUI
#if LOOM_PIXEL_PROOF
import CLoomHost
#endif
struct Step: Codable {
    var op: String
    var index: Int? = nil, source: String? = nil, args: Int? = nil, width: Double? = nil, height: Double? = nil
}
struct Script: Codable {
    var name: String, scenario: String
    var steps: [Step]
}
struct Symbol: Codable {
    var name: String, kind: String
    var index: Int32 = 0, arity: Int = 0
}
struct Plan: Codable {
    var version = 1
    var scripts: [Script], functions: [Symbol]
}
#if os(Linux)
private let proofTextMeasurementNames = ["text.measure", "text.size", "text.drawingSize"]

// Linux runtime-proof only: use deterministic 8 × 16 cells when the host query has no reply.
// This substitute does not define production text layout.
private func proofTextMeasurement(_ name: String, _ args: [Value]) -> Value? {
    guard let source = args.first else { return nil }
    let text: String
    if case .list = source {
        text = LoomSpans.plainText(source)
    } else if case .spans = source {
        text = LoomSpans.plainText(source)
    } else {
        text = source.text
    }
    let columns: Int
    if let width = args.count > 2 ? args[2].asDouble : nil, width.isFinite, width > 0 {
        columns = max(1, Int(min(8_000_000, width) / 8))
    } else {
        columns = 1_000_000
    }
    var rows = 0, longest = 0
    if !text.isEmpty {
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let count = line.utf16.count
            rows += max(1, (count + columns - 1) / columns)
            longest = max(longest, count)
        }
        if let limit = args.count > 3 ? args[3].asInt : nil, limit > 0 {
            rows = min(rows, limit)
        }
    }
    let size: [Value] = [.double(Double(min(columns, longest) * 8)), .double(Double(rows * 16))]
    return .list(name == "text.drawingSize" ? size : size + [.int(rows)])
}
#endif
func proofScenarios(_ page: URL) throws -> LoomScenarioFile {
    let json = page.deletingPathExtension().appendingPathExtension("mock.json")
    let loom = page.deletingPathExtension().appendingPathExtension("mock.loom")
    if FileManager.default.fileExists(atPath: json.path), !FileManager.default.fileExists(atPath: loom.path) {
        return try LoomScenarioFile(desktopFile: json)
    }
    return try LoomScenarioFile.load(beside: page)
}
func prepare(_ page: URL, into dir: URL, tools: LoomDeveloperTools) throws {
    let fm = FileManager.default, registry = try tools.fixtureRegistry(for: page)
    let document = try page.pathExtension == "loomb" ? Document(data: Data(contentsOf: page), limits: .bundled) :
        tools.compileFixtureScreen(page, registry: registry)
    try fm.createDirectory(at: dir, withIntermediateDirectories: true)
    let target = dir.appendingPathComponent("page.loomb")
    try (page.pathExtension == "loomb" ? Data(contentsOf: page) : document.encoded()).write(to: target)
    let counts = [document.state.count, document.functions.count, document.exprs.count, document.actions.count, document.nodes.count, Int(document.root)]
    try Data(counts.map(String.init).joined(separator: "\t").utf8).write(to: dir.appendingPathComponent("model.tsv"))
    func sibling(_ url: URL, _ suffix: String) -> URL { url.deletingPathExtension().appendingPathExtension(suffix) }
    for suffix in ["libraries.json", "mock.loom", "mock.json", "test.loom"] {
        let file = sibling(page,suffix)
        if fm.fileExists(atPath: file.path) { try Data(contentsOf: file).write(to: sibling(target,suffix)) }
        else if fm.fileExists(atPath: sibling(target,suffix).path) { try fm.removeItem(at: sibling(target,suffix)) }
    }
    let scenarios = try proofScenarios(page)
    func mockSteps(_ name: String) throws -> [Step] {
        try scenarios.resolve(name).actions.indices.map { Step(op: "mock", index: $0) }
    }
    var scripts = try scenarios.names.map { name -> Script in
        var steps = try mockSteps(name)
        if !(try scenarios.resolve(name)).update.isEmpty { steps.append(Step(op: "update")) }
        steps += document.handlers.map { Step(op: "handle", source: $0.name, args: $0.parameters) }
        steps += [Step(op: "scrollIfPresent"), Step(op: "frame"), Step(op: "idle")]
        return Script(name: name, scenario: name, steps: steps)
    }
    let tests = sibling(page,"test.loom")
    if fm.fileExists(atPath: tests.path) {
        let blocks = try LoomFixtureBlock.parse(String(contentsOf: tests, encoding: .utf8), keyword: "test")
        guard !blocks.isEmpty else { throw LoomToolError("empty test fixture") }
        for block in blocks {
            var steps = block.steps[...], scenario = "default"
            if let first = steps.first, ["fixture","scenario"].contains(first.name) {
                guard first.arguments.count == 1, let selected = try first.arguments[0].expression.constant().asString else { throw LoomToolError("invalid fixture selection") }
                scenario = selected
                steps.removeFirst()
            }
            let commands = steps.indices.map { Step(op: "fixture", index: $0, source: block.name) }
            scripts.append(Script(name: "test " + block.name, scenario: scenario, steps: try mockSteps(scenario) + commands))
        }
    }
    let functions = (document.symbols?.documentFunctions ?? [:]).sorted { $0.key < $1.key }.map { name, f -> Symbol in
        switch f {
        case let .pure(index,arity): return Symbol(name: name, kind: "pure", index: index, arity: arity)
        case let .action(async): return Symbol(name: name, kind: async ? "async" : "action")
        case .higherOrder: return Symbol(name: name, kind: "higher")
        }
    }
    try String(scripts.reduce(0) { $0 + 1 + $1.steps.count }).write(to: dir.appendingPathComponent("steps"), atomically: false, encoding: .utf8)
    try page.path.write(to: dir.appendingPathComponent("name"), atomically: false, encoding: .utf8)
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted,.sortedKeys,.withoutEscapingSlashes]
    try encoder.encode(Plan(scripts: scripts, functions: functions)).write(to: dir.appendingPathComponent("script.json"))
}
final class SceneFrames {
    var scenes = [ObjectIdentifier: SceneDriver3D]()
    func pixels(for element: Element) -> [UInt8]? { scenes[ObjectIdentifier(element)]?.pixels }
    var previous = 0.0
    func frame(_ screen: LoomTestScreen) {
        let elapsed = screen.test.seconds - previous
        previous = screen.test.seconds
        let runtime = screen.runtime
        guard SceneDriver3D.applies(to: runtime.document) else { return }
        let containers = SceneDriver3D.containers(in: runtime.root)
        let live = Set(containers.map(ObjectIdentifier.init))
        scenes = scenes.filter { live.contains($0.key) }
        for (i, element) in containers.enumerated() {
            let key = ObjectIdentifier(element)
            let scene = scenes[key] ?? SceneDriver3D(trust: .app, materials: SceneDriver3D.materials(in: runtime.document))
            scenes[key] = scene
            scene.sync(element, primary: i == 0)
            scene.advance(elapsed)
            if scene.needsDraw {
                _ = scene.draw(width: max(1, min(1024, Int(element.frame.width))), height: max(1, min(1024, Int(element.frame.height))))
            }
        }
    }
}
func replay(_ dir: URL, bench: Bool, tools: LoomDeveloperTools) throws {
    let file = dir.appendingPathComponent("page.loomb"), data = try Data(contentsOf: file)
    let plan = try JSONDecoder().decode(Plan.self, from: Data(contentsOf: dir.appendingPathComponent("script.json")))
    guard plan.version == 1, !plan.scripts.isEmpty else { throw LoomToolError("unsupported or empty plan") }
    let scenarios = try proofScenarios(file)
    let tests = dir.appendingPathComponent("page.test.loom")
    let blocks = FileManager.default.fileExists(atPath: tests.path) ? try LoomFixtureBlock.parse(String(contentsOf: tests, encoding: .utf8), keyword: "test") : []
    let baseRegistry = try tools.fixtureRegistry(for: file)
    let mode = CommandLine.arguments[1], pixels = mode == "pixels"
    let project = mode == "project" || mode == "drawing-hosts", core = project || mode == "core"
    let model = dir.appendingPathComponent("sample.tgm")
    if pixels && FileManager.default.fileExists(atPath: model.path) {
        ModelLibrary.registerPayload(name: "sample", data: try Data(contentsOf: model))
    }
    let hosts = project || (pixels && CommandLine.arguments.count == 5) ? try FileHandle(forWritingTo: URL(fileURLWithPath: CommandLine.arguments[pixels ? 4 : 3])) : nil
    defer { try? hosts?.close() }
    var step = 0
    for script in plan.scripts {
        let registry = LoomLibraries().merged(with: baseRegistry)
        var scenario = try scenarios.resolve(script.scenario)
        if registry.function("theme.key") != nil, scenario.libraries["theme.key"] == nil {
            scenario.libraries["theme.key"] = .int(scenario.theme == "dark" ? 2 : 1)
        }
        var clock: (() -> Double) = { 0 }
        let now = { clock() }
        registry.implement("time.media") { _ in .double(now()) }
        LoomHostMotion.now = now
        LoomStandardLibrary.hostTime = LoomHostTime(now: now, date: { 1_700_000_000 + now() }, wait: { _,_ in {} })
        var identifier = 0
        LoomStandardLibrary.hostTime?.timerIdentifier = { identifier += 1; return String(identifier) }
        let start = DispatchTime.now().uptimeNanoseconds
        var document = try Document(data: data, limits: .bundled)
        let symbols = LoomDebugSymbols()
        for f in plan.functions {
            switch f.kind {
            case "pure": symbols.documentFunctions[f.name] = .pure(index: f.index, arity: f.arity)
            case "action", "async": symbols.documentFunctions[f.name] = .action(async: f.kind == "async")
            default: symbols.documentFunctions[f.name] = .higherOrder
            }
        }
        document.symbols = symbols
#if os(Linux)
        if mode == "project", ProcessInfo.processInfo.environment["LOOM_PROOF_TEXT_MEASURE_FALLBACK"] == "1",
           document.functions.contains(where: { proofTextMeasurementNames.contains($0) }) {
            // TextQueries installs the portable text entries from Environment.init.
            // Initialize it before capturing the entries that the recorder wraps below.
            _ = try Environment(nil)
        }
#endif
        let queries = LoomStandardLibrary.environmentQueries
        let drawnScale = pixels ? Double(CommandLine.arguments[3]).map(Value.double) : nil
        var extraCalls: [Value] = [], overlayReplies: [String: [[Value]]] = [:], rebound = (0..<0, 0..<0)
        let overlays = ["effects.fly", "effects.play"].filter(document.functions.contains)
        func recordOverlay(_ name: String, in registry: LoomLibraries, through live: LoomLibraries) {
            registry.implementAction(name) { args, call in
                if pixels { extraCalls.append(.list([.string(name), .string("action"), .list(args), .bool(false), .null, .null])) }
                let i = overlayReplies[name, default: []].count
                overlayReplies[name, default: []].append([])
                let start = now()
                let forwarded = LoomCall(id: call.id, origin: call.renderer, current: call.current,
                                         previous: call.previous, trust: call.trust) { handler, values in
                    overlayReplies[name]?[i].append(.record(["handler": .string(handler), "args": .list(values),
                                                              "delayMs": .double((now() - start) * 1000)]))
                    call.send(handler, values)
                }
                live.callAction(name, args, forwarded)
            }
        }
        if hosts != nil {
            for name in overlays where project && scenario.libraries[name] == nil { recordOverlay(name, in: registry, through: baseRegistry) }
            for name in document.functions {
                if let query = queries[name] {
                    LoomStandardLibrary.environmentQueries[name] = { args, environment in
                        let reply = query(args, environment)
#if os(Linux)
                        if mode == "project", reply == .null, proofTextMeasurementNames.contains(name),
                           let fallback = proofTextMeasurement(name, args) {
                            extraCalls.append(.list([.string(name), .string("pure"), .list(args), .bool(true), fallback]))
                            return fallback
                        }
#endif
                        extraCalls.append(.list([.string(name), .string("pure"), .list(args), .bool(true), reply]))
                        return reply
                    }
                }
                if ["theme.scale", "theme.components"].contains(name), registry.function(name, kind: .source) != nil {
                    registry.implementSource(name) { args, call, emit in
                        let theme = call.renderer as? LoomThemeReader
                        let reply = name == "theme.scale" ? drawnScale ?? theme?.loomBackingScale : theme?.loomColorComponents(args.first ?? .null) ?? .null
                        extraCalls.append(.list([.string(name), .string("source"), .list(args), .bool(reply != nil), reply ?? .null]))
                        if let reply { emit(reply) }
                        return {}
                    }
                }
            }
        }
        if pixels, hosts != nil {
            LoomTextMeasure.measured = { name, args, reply in
                let call = Value.list([.string(name), .string("pure"), .list(args), .bool(true), reply])
                if !extraCalls.contains(call) { extraCalls.append(call) }
            }
        }
        defer { (LoomStandardLibrary.environmentQueries, LoomTextMeasure.measured) = (queries, nil) }
        let screen = try tools.openFixture(document, scenario: scenario, registry: registry)
        if pixels, hosts != nil, let live = screen.runtime.libraries {
            let traced = LoomLibraries().merged(with: live)
            for name in document.functions where name.hasPrefix("g3d.") && live.function(name, kind: .action) != nil {
                traced.implementAction(name) { args, call in
                    extraCalls.append(.list([.string(name), .string("action"), .list(args), .bool(false), .null, .null]))
                    live.callAction(name, args, call)
                }
            }
            for name in overlays { recordOverlay(name, in: traced, through: live) }
            let opened = (screen.test.recordedCalls.count, extraCalls.count)
            screen.runtime.libraries = traced
            rebound = (opened.0..<screen.test.recordedCalls.count, opened.1..<extraCalls.count)
        }
        clock = { [weak test = screen.test] in test?.seconds ?? 0 }
        if mode == "drawing-hosts" { screen.runtime.publishViewSize(screen.test.size(for: document)) }
        let frame = SceneFrames()
        try screen.execute(.record(["advance": .int(0)]))
        var snapshot = Snapshot()
        var (event, arguments) = ("open", Value.record(scenario.state))
        if core {
            ProofSurface.input = { op, args in
                if op == "focus" && event != "focus" { return }
                if op == "focus" && args.isEmpty { event = "observe"; return }
                event = op
                arguments = .list(args)
            }
            screen.test.observeCommand = { [weak screen] op, positional, named in
                switch op {
                case "set": (event, arguments) = (op, .record(named))
                case "handle": (event, arguments) = (op, .list(positional + (named["args"]?.asList ?? [])))
                case "expect", "expectCall", "expectEvent": event = "observe"
                case "scroll": (event, arguments) = (op, .list([named["id"] ?? .null, named["to"] ?? .null] + positional))
                case "tap":
                    var args = positional
                    if let id = positional.first?.asString, let target = screen?.runtime.root?.descendant(id: id), target.style.tapPoint {
                        let frame = LoomFocusTraversal.absoluteFrame(target)
                        let x = named["x"]?.asDouble ?? frame.width / 2
                        let y = named["y"]?.asDouble ?? frame.height / 2
                        args += [.double(x), .double(y), .double(frame.minX + x), .double(frame.minY + y), .list([])]
                    }
                    (event, arguments) = (op, .list(args))
                case "move": (event, arguments) = (op, .list(positional + (named["to"].map { [$0] } ?? [])))
                case "type", "menu", "focus", "select": (event, arguments) = (op, .list(positional))
                default: event = op
                }
            }
        }
        defer { ProofSurface.input = nil }
        func sample(_ name: String, since start: UInt64) throws {
            frame.frame(screen)
            if pixels {
                #if LOOM_PIXEL_PROOF
                try PixelCapture.write(step, runtime: screen.runtime, size: screen.test.size(for: document), time: screen.test.seconds)
                #else
                throw LoomToolError("pixel recorder was not built")
                #endif
            } else if core {
                let slots = Dictionary(uniqueKeysWithValues: zip(document.state.map(\.name), screen.runtime.slots))
                packet(encoded(.string(event), event == "advance" ? .double(screen.test.seconds) : arguments, .record(slots)), to: .standardOutput)
            } else if bench {
                let elapsed = DispatchTime.now().uptimeNanoseconds - start
                #if os(macOS)
                var usage = proc_taskinfo()
                let size = Int32(MemoryLayout.size(ofValue: usage))
                guard proc_pidinfo(getpid(), PROC_PIDTASKINFO, 0, &usage, size) == size else { fatalError("resident memory unavailable") }
                let resident = usage.pti_resident_size
                #else
                let resident = UInt64(ProcessMemory.megabytes * 1_048_576)
                #endif
                print("\(step)\t\(name)\t\(elapsed)\t\(resident)")
            }
            if project || (!core && !bench && !pixels) {
                snapshot.write(screen, step: step, name: name, theme: scenario.theme == "dark" ? .dark : .light, scenePixels: project ? { _ in nil } : frame.pixels, framed: project)
            }
            step += 1
        }
        try sample("open " + script.name, since: start)
        for command in script.steps {
            let start = DispatchTime.now().uptimeNanoseconds
            event = command.op
            arguments = .null
            var assertion: String?
            do {
                switch command.op {
                case "mock":
                    guard let i = command.index, scenario.actions.indices.contains(i) else { throw LoomToolError("invalid mock index") }
                    try screen.execute(scenario.actions[i])
                case "update": try screen.execute(.record(["set": .record(scenario.update)]))
                case "handle":
                    guard let name = command.source, let count = command.args, (0...255).contains(count) else { throw LoomToolError("invalid handler") }
                    try screen.execute(.record(["handle": .record(["name": .string(name), "args": .list(Array(repeating: .null, count: count))])]))
                case "fixture":
                    guard let block = blocks.first(where: { $0.name == command.source }), let i = command.index, block.steps.indices.contains(i) else { throw LoomToolError("invalid fixture command") }
                    let fixture = block.steps[i]
                    do {
                        if fixture.name == "hover" {
                            let at = try fixture.arguments.map { try $0.expression.constant().asDouble }
                            guard at.count == 2, let x = at[0], let y = at[1] else { throw LoomToolError("hover expects x and y") }
                            #if LOOM_PIXEL_PROOF
                            PixelCapture.hover(screen.runtime, x, y)
                            #endif
                            event = "hover"
                            arguments = .list([.double(x), .double(y)])
                        } else {
                            try screen.execute(fixture)
                        }
                    } catch where fixture.name == "expect" || fixture.name == "expectCall" || fixture.name == "expectEvent" {
                        let message = "\(script.name), step \(step), fixture line \(fixture.line): \(error)"
                        FileHandle.standardError.write(Data(("ASSERT " + message.replacingOccurrences(of: "\n", with: "\\n") + "\n").utf8))
                        event = "observe"
                        assertion = message
                    }
                case "scrollIfPresent":
                    if let target = screen.firstScrollable(includeHorizontal: true) { screen.scroll(target, by: 240) } else { event = "observe" }
                    screen.update()
                case "frame":
                    try screen.execute(.record(["advance": .double(1000.0 / 60)]))
                    LoomHostMotion.advance(to: now())
                    screen.update()
                case "resize":
                    guard let w = command.width, let h = command.height, (1...2048).contains(w), (1...2048).contains(h),
                          !pixels, let view = screen.runtime.delegate as? LoomView else { throw LoomToolError("invalid or unsupported viewport resize") }
                    view.setFrameSize(CGSize(width: w, height: h))
                    screen.update()
                    arguments = .list([.double(w), .double(h)])
                case "idle": screen.update()
                default: throw LoomToolError("unknown step \(command.op)")
                }
            } catch { throw LoomToolError("\(script.name), step \(step) \(command.source ?? command.op): \(error)") }
            try sample(command.source.map { command.op + " " + $0 } ?? command.op, since: start)
            if let assertion, !bench && !core && !pixels {
                FileHandle.standardOutput.write(Data("\(step - 1)\t-\tassertion\t\(string(assertion))\n".utf8))
            }
        }
        if let hosts {
            let size = screen.test.size(for: document)
            func overlayReply(_ name: String) -> Value? {
                (overlayReplies[name]?.removeFirst()).map { .record(["replies": .list($0)]) }
            }
            let calls = screen.test.recordedCalls.map { name, args, answer, kind -> Value in
                var reply = answer
                if scenario.libraries[name] != nil, case let .record(fields) = answer,
                   !Set(fields.keys).isDisjoint(with: ["value", "publish", "reply", "replies"]) {
                    reply = fields["value"]
                }
                let response: Value
                if let overlay = overlayReply(name) { response = overlay }
                else if kind != "pure" { response = answer ?? .null }
                else if case let .record(spec)? = scenario.libraries[name], spec["sequence"] != nil { response = .string("sequence") }
                else if name == "time.media" { response = .string(scenario.libraries[name] == nil ? "clock" : "fixed") }
                else { response = .null }
                return .list([.string(name), .string(kind), .list(args), .bool(reply != nil), reply ?? .null, response])
            }
            func boundOnce(_ calls: [Value], _ rebound: Range<Int>) -> [Value] {
                var dropped: Set<Int> = []
                for call in calls[rebound].compactMap(\.asList) where call[1] == .string("source") {
                    let first = calls[..<rebound.lowerBound].indices.first { !dropped.contains($0) && calls[$0].asList?.prefix(3) == call.prefix(3) }
                    if let first { dropped.insert(first) }
                }
                return calls.indices.filter { !dropped.contains($0) }.map { calls[$0] }
            }
            let answered = extraCalls.map { call -> Value in
                guard let fields = call.asList, let overlay = fields[0].asString.flatMap(overlayReply) else { return call }
                return .list(fields.dropLast() + [overlay])
            }
            var fields: [Value] = [.int(1 + script.steps.count), .double(size.width), .double(size.height),
                             .bool(scenario.theme == "dark"), .list(boundOnce(calls, rebound.0) + boundOnce(answered, rebound.1)), .bool(scenario.direction == "rtl")]
            if !scenario.strings.isEmpty { fields.append(.record(scenario.strings)) }
            packet(encoded(.list(fields)), to: hosts)
        }
        if !bench && !core && !pixels {
            FileHandle.standardOutput.write(Data("\(step - 1)\t-\tcomplete\tt\n".utf8))
        }
    }
}

do {
    let args = Array(CommandLine.arguments.dropFirst())
    if args == ["locale"] { try serveLocale(); exit(0) }
    guard args.count >= 2 else { throw LoomToolError("usage: loom-runtime-record prepare PAGE BUNDLE | record BUNDLE | bench BUNDLE") }
    let root = ProcessInfo.processInfo.environment["LOOM_PROOF_PROFILE"].map { URL(fileURLWithPath: $0) }
    let profile = try root.map { try LoomHostProfileFile.load($0) } ?? .engine
    if let modules = root?.appendingPathComponent("modules"), FileManager.default.fileExists(atPath: modules.path) {
        for url in try FileManager.default.contentsOfDirectory(at: modules, includingPropertiesForKeys: nil) where url.pathExtension == "loom" {
            LoomHostModules.register("telegram:" + url.deletingPathExtension().lastPathComponent, text: try String(contentsOf: url, encoding: .utf8))
        }
    }
    var tooling = profile.tooling
    tooling.stringsPath = "Localizable.strings"
    let tools = LoomDeveloperTools(root: root, libraries: [LoomGallery.messageFinderLibrary, tooling.galleryMessages], profile: profile.with(tooling: tooling))
    LoomStandardLibrary.reduceMotionOverride = false
    LoomView.makeSurface = { ProofSurface($0) }
    #if LOOM_PIXEL_PROOF
    let borrowedFonts = (args[0] == "pixels" || args[0] == "drawing-hosts") && loom_ink_begin()
    defer { if borrowedFonts { loom_ink_end() } }
    if args[0] == "pixels" { try PixelCapture.install(args.dropFirst(2).first) }
    if args[0] == "drawing-hosts" { try PixelCapture.installTextQueries() }
    #endif
    switch (args[0], args.count) {
    case ("strings",2):
        let strings = LoomPortableCheck.loadStrings(URL(fileURLWithPath: args[1]))
        FileHandle.standardOutput.write(encoded(.record(strings.mapValues(Value.string))))
    case ("clusters",2):
        let titles = try JSONDecoder().decode([String].self, from: Data(contentsOf: URL(fileURLWithPath: args[1])))
        var data = Data()
        var spellings = [Character: Int]()
        for title in titles {
            var end = 0
            let clusters: [Value] = title.map { ch in
                end += ch.utf8.count
                if spellings[ch] == nil { spellings[ch] = spellings.count }
                return .list([.int(end), .int(spellings[ch]!), .bool(ch.isWhitespace)])
            }
            coreValue(.list([.string(title), .list(clusters)]), into: &data)
        }
        FileHandle.standardOutput.write(data)
    case ("generate",2):
        let folder = URL(fileURLWithPath: args[1])
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for page in LoomGallery.pages {
            let dir = folder.appendingPathComponent("gallery").appendingPathComponent(page.id)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try Data(page.source.utf8).write(to: dir.appendingPathComponent("page.loom"))
            for (key, text) in page.modules { try Data(text.utf8).write(to: dir.appendingPathComponent(key)) }
        }
        for scene in Scenario.all {
            var seed = SeededData(seed: scene.seed)
            let state = scene.state(&seed)
            var mock: [String: Any] = ["state": state.mapValues(\.json), "width": Double(min(2048, scene.size.width)), "height": Double(min(2048, scene.size.height))]
            if scene.name == "chatlist-live" { mock["update"] = ["connection": "Connecting"] }
            try JSONSerialization.data(withJSONObject: mock, options: [.sortedKeys]).write(to: folder.appendingPathComponent(scene.name + ".mock.json"))
        }
    case ("prepare",3): try prepare(URL(fileURLWithPath: args[1]), into: URL(fileURLWithPath: args[2]), tools: tools)
    case ("record",2), ("bench",2), ("core",2), ("project",3), ("drawing-hosts",3), ("pixels",3), ("pixels",4): try replay(URL(fileURLWithPath: args[1]), bench: args[0] == "bench", tools: tools)
    default: throw LoomToolError("invalid recorder arguments")
    }
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}

#if LOOM_CAPTURE
import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomDesktop) import LoomRenderer
#if LOOM_PORTABLE
@_spi(LoomDesktop) import LoomTools
#endif

extension Screen {
    func scrollFixture(_ list: Element, by distance: CGFloat) -> CGPoint {
        let horizontal = list.kind == .hscroll
        let previous = horizontal ? list.scrollOffset.x : list.scrollOffset.y
        let upper = horizontal ? max(0, list.contentSize.width - list.frame.width) : list.maxScrollOffset
        let next = max(0, min(upper, previous + distance))
        apply(ScrollStep(targetID: list.style.id, axis: horizontal ? .horizontal : .vertical, newOffset: next, consumed: next - previous), to: list)
        return horizontal ? CGPoint(x: next - previous, y: 0) : CGPoint(x: 0, y: next - previous)
    }
}

struct CheckReport: Encodable {
    struct Run: Encodable {
        let data: String
        let rows: Int
        let size: [Int]
        let steps: [String]
        let frames: Int
        let seconds: Double
    }

    let document: String
    var runs: [Run] = []
    var findings: [CheckFinding] = []
    var pictures: [ScreenPictureSet.Entry]?

    var text: String {
        let file = URL(fileURLWithPath: document).lastPathComponent
        return findings.map { "\(file):\($0.line): \($0.kind): \($0.message) (\($0.element), data \($0.data), step \($0.step), frame \($0.frame))" }.joined(separator: "\n")
    }
}

enum ScreenCheck {
    static let data = ["mock", "none", "one", "many"]
    static let steps = ["open", "scroll", "resize", "close"]
    private static var body: (() -> Bool)?
    private static var drawPicture: (() -> Void)?

    static func run(_ file: URL, options: Options, kinds: [any CheckKind.Type] = CheckKinds.all) throws -> CheckReport {
        let wanted = options.checkSteps ?? steps, cases = options.checkData ?? data
        let chosen = kinds.filter { options.checkKinds?.contains($0.name) != false }
        if let unknown = wanted.first(where: { !steps.contains($0) }) { throw Failure("unknown step \(unknown); steps: \(steps.joined(separator: ", "))") }
        if let unknown = cases.first(where: { !data.contains($0) }) { throw Failure("unknown data \(unknown); data: \(data.joined(separator: ", "))") }
        if let unknown = options.checkKinds?.first(where: { name in !kinds.contains { $0.name == name } }) { throw Failure("unknown finding \(unknown); findings: \(kinds.map { $0.name }.joined(separator: ", "))") }
        var report = CheckReport(document: file.path), seen: Set<String> = []
        let pictures = try options.checkPictures.map(ScreenPictureSet.init)
        typealias Job = (data: String, variant: ScreenPictureSet.Variant?)
        if pictures != nil {
            guard !cases.isEmpty, Set(cases).count == cases.count else { throw Failure("--pictures needs one or more distinct data names") }
        }
        let jobs: [Job] = cases.map { ($0, nil) }
        var waiting = jobs[...]
        var running: (runner: Runner, rows: Int, started: ContinuousClock.Instant)?
        var opened: ((Job, Int) throws -> (Runner, Int))?
        try host(scale: options.scale) {
            if opened == nil {
                let prelude = try Prelude.cached(options.prelude)
                var registry = prelude.libraries
                #if LOOM_PORTABLE
                registry = try LoomPortableCheck.fixtureRegistry(for: file, base: registry)
                #endif
                let document = try Screen.compile(file, prelude: prelude, registry: registry)
                let base = try Scenario(options.mock, name: options.scenario)
                opened = { job, many in
                    let scenario = job.variant?.scenario(base, document: document) ?? base
                    let size = job.variant?.size ?? options.size ?? CGSize(width: scenario.width ?? 380, height: scenario.height ?? 720)
                    let scale = job.variant == nil ? options.scale : 1
                    func screen(_ many: Int) throws -> (screen: Screen, rows: Int) {
                        var values = scenario, settings = options
                        let (state, rows) = CheckData.state(job.data, document: document, mock: scenario.state, many: many)
                        values.state = state
                        settings.size = size
                        settings.scale = scale
                        let fixture = Screen.Fixture(document: document, scenario: values, registry: registry, libraries: { $0 }, prepare: { _ in }, moves: job.variant == nil)
                        let screen = try Screen(settings, fixture: fixture)
                        if job.variant?.long == true { screen.environment.strings = screen.environment.strings.mapValues(ScreenPictureSet.Variant.longer) }
                        return (screen, rows)
                    }
                    var many = many
                    if job.data == "many", many > CheckData.manyBuilt {
                        let small = try screen(CheckData.manyBuilt / 2)
                        if small.rows > 0 {
                            let before = eagerRows(small.screen, size: size, scale: scale)
                            let after = eagerRows(try screen(CheckData.manyBuilt).screen, size: size, scale: scale)
                            if after >= before + max(4, before / 4) { many = CheckData.manyBuilt }
                        }
                    }
                    let made = try screen(many)
                    return (Runner(made.screen, size: size, scale: scale, data: job.data, steps: job.variant == nil ? wanted : ["open"],
                                   kinds: job.variant == nil ? chosen.map { $0.init() } : [], variant: job.variant), made.rows)
                }
            }
            if let (runner, rows, started) = running, let open = opened {
                if rows > CheckData.manyBuilt, runner.buildsEveryRow {
                    let (smaller, count) = try open((runner.data, runner.variant), CheckData.manyBuilt)
                    running = (smaller, count, started)
                    return true
                }
                if runner.advance() { return true }
                runner.finish()
                for finding in runner.findings where seen.insert("\(finding.kind) \(finding.line)").inserted { report.findings.append(finding) }
                report.runs.append(.init(data: runner.data, rows: rows, size: [Int(runner.size.width), Int(runner.size.height)], steps: wanted,
                                         frames: runner.index, seconds: (.now - started) / .seconds(1)))
                running = nil
            }
            guard !waiting.isEmpty, let open = opened else { return false }
            let started = ContinuousClock.now
            let (runner, rows) = try open(waiting.removeFirst(), CheckData.many)
            running = (runner, rows, started)
            return true
        }
        if let pictures, let open = opened {
            var entries: [ScreenPictureSet.Entry] = []
            for name in cases {
                for variant in ScreenPictureSet.variants {
                    entries.append(try capturePicture(pictures, variant: variant, data: name) { many in try open((name, variant), many) })
                }
            }
            try pictures.publish()
            report.pictures = entries
        }
        return report
    }

    private static func capturePicture(_ set: ScreenPictureSet, variant: ScreenPictureSet.Variant, data: String,
                                       make: (Int) throws -> (Runner, Int)) throws -> ScreenPictureSet.Entry {
        var running: (Runner, Int)?
        var next = true, count = CheckData.many
        var failure: Error?
        let capturing = GlassHost.capturing, instant = PressFades.areInstant
        GlassHost.capturing = true
        PressFades.areInstant = true
        defer {
            GlassHost.capturing = capturing
            PressFades.areInstant = instant
            drawPicture = nil
            body = nil
        }
        let captured = withoutActuallyEscaping(make) { make in
            drawPicture = {
                guard failure == nil else { return }
                do {
                    if running == nil { running = try make(count) }
                    guard let (runner, _) = running else { return }
                    if next {
                        _ = runner.advance()
                        next = false
                    } else {
                        runner.redraw()
                    }
                } catch { failure = error }
            }
            body = {
                guard failure == nil, let (runner, rows) = running else { return false }
                if rows > CheckData.manyBuilt, runner.buildsEveryRow {
                    running = nil
                    count = CheckData.manyBuilt
                } else if runner.index == 45 {
                    return false
                }
                next = true
                return true
            }
            defer {
                drawPicture = nil
                body = nil
            }
            return loom_host_capture(set.path(variant, data: data).path, Float(variant.size.width), Float(variant.size.height), 1,
                                     { _, _, _, _ in ScreenCheck.drawPicture?() }, { _, _, _, _, _, _ in },
                                     { _, _, _, _, _ in }, { _, _, _ in }, { _ in ScreenCheck.body?() ?? false })
        }
        if let failure { throw failure }
        guard captured, let (runner, rows) = running, runner.index == 45 else {
            throw Failure("could not capture the final open frame for " + data)
        }
        return try set.entry(screen: runner.screen, variant: variant, data: data, rows: rows, frame: runner.index - 1)
    }

    private static func eagerRows(_ screen: Screen, size: CGSize, scale: Double) -> Int {
        screen.frame(size, scale: scale, time: 1)
        var count = 0
        func visit(_ e: Element) {
            if e.kind == .forEach, !e.isLazy { count += e.children.count }
            e.children.forEach(visit)
        }
        if let root = screen.runtime.root { visit(root) }
        return count
    }

    static func host(scale: Double, picture: URL? = nil, size: CGSize = CGSize(width: 16, height: 16), frame: @convention(c) (Float, Float, Float, Double) -> Void = { _, _, _, _ in }, _ turn: () throws -> Bool) throws {
        let image = picture ?? FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        defer { if picture == nil { try? FileManager.default.removeItem(at: image) } }
        var failure: Error?
        var captured = false
        withoutActuallyEscaping(turn) { turn in
            body = {
                do { return try turn() } catch {
                    failure = error
                    return false
                }
            }
            defer { body = nil }
            captured = loom_host_capture(image.path, Float(size.width), Float(size.height), Float(scale), frame, { _, _, _, _, _, _ in },
                                         { _, _, _, _, _ in }, { _, _, _ in }, { _ in ScreenCheck.body?() ?? false })
        }
        if let failure { throw failure }
        guard captured else { throw Failure("could not start the headless host") }
    }

    private final class Runner {
        private enum Turn {
            case rest
            case scroll(CGFloat)
            case resize(CGFloat)
        }

        private static let frameTime = 1.0 / 60
        let screen: Screen
        let variant: ScreenPictureSet.Variant?
        private let scale: Double
        private let kinds: [any CheckKind]
        private var turns: [(step: String, turn: Turn)] = []
        private(set) var findings: [CheckFinding] = []
        private(set) var index = 0
        private var views = 0
        var buildsEveryRow: Bool { index == 1 && views > 4_000 }
        private(set) var size: CGSize
        let data: String
        private var time: Double
        private var changes = -1
        private var animated = 0.0
        private var rows: [ObjectIdentifier: [Value]] = [:]
        private var list: Element?
        private let pictures = CheckPictures()

        init(_ screen: Screen, size: CGSize, scale: Double, data: String, steps: [String], kinds: [any CheckKind], variant: ScreenPictureSet.Variant?) {
            (self.variant, self.screen, self.size, self.scale) = (variant, screen, size, scale)
            (self.data, self.kinds) = (data, kinds)
            time = screen.pageTime.map { $0 - Self.frameTime } ?? 1
            turns = steps.flatMap { step in Self.turns(step, width: size.width).map { (step, $0) } }
            screen.clock.uptime = { [unowned self] in time }
            pictures.hold(screen.images)
            for kind in kinds { kind.start(screen) }
            screen.observePageAnimations { [weak self] duration in self?.animate(duration) }
            let announce = screen.session.flushed
            screen.session.flushed = { [unowned self] result, animation in
                announce?(result, animation)
                animate(max(result.animation, animation))
            }
        }

        private func animate(_ duration: Double) { if duration > 0 { animated = max(animated, time + duration) } }

        private static func turns(_ step: String, width: CGFloat) -> [Turn] {
            func rest(_ count: Int) -> [Turn] { Array(repeating: .rest, count: count) }
            func scroll(_ count: Int, by distance: CGFloat) -> [Turn] { Array(repeating: .scroll(distance), count: count) }
            switch step {
            case "open":
                return rest(45)
            case "scroll":
                return scroll(60, by: -40) + scroll(30, by: 40) + rest(20) + scroll(30, by: 40) + rest(20)
            case "resize":
                return [width - 60, width + 120, width].flatMap { [.resize(max(200, $0))] + rest(10) }
            default:
                return []
            }
        }

        func redraw() { screen.frame(size, scale: scale, time: time) }

        func advance() -> Bool {
            guard index < turns.count else { return false }
            let (step, turn) = turns[index]
            var changed = CheckFrame.Changes()
            switch turn {
            case .rest: break
            case .scroll(let distance):
                if index == 0 || list?.parent == nil { list = scroller() }
                if let list { changed.scrolled[ObjectIdentifier(list)] = screen.scrollFixture(list, by: distance) }
            case .resize(let width):
                size.width = width
                changed.resized = true
            }
            time += Self.frameTime
            _ = RunLoop.current.run(mode: .default, before: .distantPast)
            pictures.arrive(at: index)
            redraw()
            if variant != nil {
                if index == 0 { views = items().count }
                index += 1
                return true
            }
            changed.animating = time < animated + Self.frameTime
            changed.state = screen.runtime.changeCount != changes
            changed.rows = rowsChanged()
            let seen = CheckFrame(data: data, step: step, index: index, items: items(), changed: changed, screen: screen)
            views = seen.items.count
            for kind in kinds { findings += kind.see(seen) }
            index += 1
            return true
        }

        func finish() { for kind in kinds { findings += kind.finish() } }

        private func rowsChanged() -> Bool {
            guard screen.runtime.changeCount != changes else { return false }
            changes = screen.runtime.changeCount
            var changed = false
            func visit(_ e: Element) {
                if e.kind == .forEach {
                    let keys = e.isLazy ? screen.runtime.rowKeys(e) : e.children.map { $0.locals.last ?? .null }
                    if let before = rows.updateValue(keys, forKey: ObjectIdentifier(e)), before != keys { changed = true }
                }
                e.children.forEach(visit)
            }
            if let root = screen.runtime.root { visit(root) }
            return changed
        }

        private func scroller() -> Element? {
            var best: (element: Element, area: CGFloat)?
            func visit(_ e: Element) {
                if e.kind.isScroll, !e.isPager {
                    let area = e.frame.width * e.frame.height
                    if area > best?.area ?? 0 { best = (e, area) }
                }
                e.children.forEach(visit)
            }
            if let root = screen.runtime.root { visit(root) }
            return best?.element
        }

        private func items() -> [CheckItem] {
            var items: [CheckItem] = []
            let sites = screen.runtime.document.symbols?.nodeSites
            func visit(_ e: Element, parent: Int?, scrollers: [ObjectIdentifier], path: String) {
                var next = parent, path = path
                if !e.kind.isTransparent {
                    let origin = screen.window(e).apply(CGPoint.zero)
                    path = e.style.id.isEmpty ? (path.isEmpty ? "\(e.kind)" : "\(path)/\(e.kind)") : e.style.id
                    if let row = e.locals.last?.asInt, e.layoutParent?.kind == .list { path += "[\(row)]" }
                    next = items.count
                    items.append(CheckItem(element: e, name: path, line: sites?[e.node]?.line ?? 0, origin: origin, size: e.frame.size, parent: parent, scrollers: scrollers))
                }
                let inner = e.kind.isScroll ? scrollers + [ObjectIdentifier(e)] : scrollers
                for child in e.children { visit(child, parent: next, scrollers: inner, path: path) }
            }
            if let root = screen.runtime.root { visit(root, parent: nil, scrollers: [], path: "") }
            return items
        }
    }
}
#endif

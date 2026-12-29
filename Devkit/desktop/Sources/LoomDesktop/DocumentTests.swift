#if LOOM_CAPTURE && LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
import LoomRenderer
@_spi(LoomDesktop) import LoomTools
import LoomUI

enum DesktopDocumentTests {
    private static var active = false
    private static var renderFrame: ((Float, Float, Float, Double) -> Void)?

    private static func withHost<T>(scale: Double, picture: URL? = nil, size: CGSize? = nil, _ body: @escaping () throws -> T) throws -> T {
        guard !active else { throw Failure("a desktop test run is already active") }
        active = true
        defer { active = false }
        var result: T?
        try ScreenCheck.host(scale: picture == nil ? scale : 1, picture: picture, size: size ?? CGSize(width: 16, height: 16), frame: { DesktopDocumentTests.renderFrame?($0, $1, $2, $3) }) {
            guard result == nil else { return false }
            result = try body()
            return picture != nil
        }
        guard let result else { throw Failure("could not start the headless desktop test host") }
        return result
    }

    private static func prepare(_ screen: URL, options: Options, width: Double? = nil) throws -> (document: Document, registry: LoomLibraries, scenario: LoomScenario, options: Options) {
        let prelude = try Prelude.cached(options.prelude)
        let registry = try LoomPortableCheck.fixtureRegistry(for: screen, base: options.drive ? prelude.withoutDialogs : prelude.libraries)
        let document = try Screen.compile(screen, prelude: prelude, registry: registry)
        var scenario = try LoomScenarioFile.load(beside: screen).resolve(options.scenario)
        try LoomTestState.validateWidth(width)
        scenario.width = width ?? scenario.width
        return (document, registry, scenario, options)
    }

    static func jsonString(_ object: Any) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        return String(decoding: data, as: UTF8.self)
    }

    static func run(_ path: URL, options: Options) throws -> LoomTestReport {
        try withHost(scale: options.scale) {
            try LoomTestReport.run(path, filter: options.filter, scenario: options.scenario) { url in
                var file = try Options([url.path])
                file.prelude = options.prelude ?? file.prelude
                file.strings = options.strings ?? file.strings
                let prelude = try Prelude.cached(file.prelude)
                let registry = try LoomPortableCheck.fixtureRegistry(for: url, base: prelude.withoutDialogs)
                let document = try LoomTestReport.compileFixture(url) {
                    try Screen.compile(url, prelude: prelude, source: $0, registry: registry)
                }
                return { try DesktopTestScreen(document, registry: registry, scenario: $0, options: file) }
            }
        }
    }

    private static func capture(_ file: URL, _ width: Float, _ height: Float, _ scale: Float) -> Bool {
        loom_host_capture(file.path, width, height, scale, { w, h, s, t in DesktopDocumentTests.renderFrame?(w, h, s, t) },
                          { _, _, _, _, _, _ in }, { _, _, _, _, _ in }, { _, _, _ in }, { _ in false })
    }

    static func drive(_ file: URL, options: Options) throws {
        let prepared = try prepare(file, options: options)
        var (scenario, moves) = try LoomScreenDriver.open(prepared.scenario)
        let data = options.checkData?.first
        if data == "long" {
            scenario = ScreenPictureSet.Variant(dark: scenario.theme == "dark", wide: false, long: true, rtl: scenario.rightToLeft).scenario(scenario, document: prepared.document)
        } else if let data {
            guard ["none", "many"].contains(data) else { throw Failure("expected none, many or long") }
            scenario.state = CheckData.state(data, document: prepared.document, mock: scenario.state, many: 12).state
        }
        var shown: DesktopTestScreen?
        renderFrame = options.out == nil ? nil : { _, _, _, _ in shown?.update() }
        defer { renderFrame = nil }
        let size = try options.out.map { _ in try LoomTestState(scenario, for: prepared.document, registry: prepared.registry, recordCalls: false).size(for: prepared.document) }
        try withHost(scale: options.scale, picture: options.out, size: size) {
            let session = try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: scenario, options: options, moves: moves)
            shown = session
            let screen = session.screen
            if data == "long" { screen.environment.strings = screen.environment.strings.mapValues(ScreenPictureSet.Variant.longer) }
            if moves { screen.painter.watch = DrawingWatch() }
            try LoomScreenDriver.run(session, inspect: { screen.elementInspector() }, sample: { screen.painter.watch?.samples ?? [:] }) { target in
                let visible = screen.reach(target).visibleFrame
                let hit = screen.hit(CGPoint(x: visible.midX, y: visible.midY)) { $0 === target || Screen.interactive($0) }
                guard let found = hit?.element else { return true }
                return !sequence(first: found, next: \.parent).contains { $0 === target }
            }
        }
    }

    private static func inspecting<T>(_ screen: URL, _ options: Options, _ body: @escaping (LoomElementInspector) throws -> T) throws -> T {
        try withHost(scale: options.scale) {
            let prepared = try prepare(screen, options: options, width: options.width)
            let session = try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: prepared.scenario, options: prepared.options)
            try session.playScenario()
            return try body(session.screen.elementInspector())
        }
    }

    static func inspect(_ screen: URL, options: Options) throws -> [[String: Any]] {
        try inspecting(screen, options) { inspector in
            let rows = inspector.inspectionTree(ElementInspectionQuery(limit: LoomTestState.inspectLimit, details: true, element: options.element, question: options.question, tokens: options.tokens ?? LoomTestState.inspectTokens))
            return try LoomTestState.requireMatchedElement(rows, element: options.element)
        }
    }

    static func query(_ screen: URL, predicate: String, options: Options) throws -> [String: Any] {
        try inspecting(screen, options) { inspector in
            let rows = inspector.inspectionOfEverything()
            return try LoomElementIndex(rows).query(predicate, tokens: options.tokens ?? LoomTestState.queryTokens)
        }
    }

    static func validate(_ screen: URL, options: Options) throws -> [[String: Any]] {
        let inset = options.inset ?? 0
        try LoomTestState.validateLayoutBounds(width: options.width, inset: inset)
        return try withHost(scale: options.scale) {
            let prepared = try prepare(screen, options: options, width: options.width)
            return try LoomTestState.validateThemes(base: prepared.scenario, width: options.width, inset: inset) { scenario, inset in
                let session = try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: scenario, options: prepared.options)
                try session.playScenario()
                let safeArea = CGRect(origin: .zero, size: session.screen.size).insetBy(dx: inset, dy: inset)
                let rows = session.screen.elementInspector().inspectionOfEverything()
                return LoomElementIndex(rows).validate(safeArea: safeArea, dark: session.screen.type.palette.isDark)
            }
        }
    }

    static func journal(_ screen: URL, writing output: URL? = nil, options: Options) throws -> LoomJournal {
        try LoomJournal.requireDiagnostics()
        var hasHost = false
        do {
            return try withHost(scale: options.scale) {
                hasHost = true
                return try LoomJournal.capture(writing: output) { diagnostics, profiler in
                    let prepared = try prepare(screen, options: options)
                    return try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: prepared.scenario, options: prepared.options, diagnostics: diagnostics, recordCalls: prepared.scenario.expectsCalls, profiler: profiler)
                }
            }
        } catch where !hasHost {
            return try LoomJournal.capture(writing: output) { _, _ -> DesktopTestScreen in throw error }
        }
    }

    static func profile(_ screen: URL, options: Options) throws -> LoomProfileReport {
        try withHost(scale: options.scale) {
            let prepared = try prepare(screen, options: options)
            let hooks = LoomProfileHooks<DesktopTestScreen>(
                make: { try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: prepared.scenario, options: prepared.options, diagnostics: $0, recordCalls: false, profiler: $1) },
                renderPasses: { Int(truncatingIfNeeded: $0.screen.frameNumber) }
            )
            return try LoomProfileReport.measure(document: prepared.document, scenario: prepared.scenario, name: options.scenario ?? "default", hooks: hooks)
        }
    }

    static func budget(_ screen: URL, options: Options, repetitions: Int = 3) throws -> [String: Any] {
        try withHost(scale: options.scale) {
            let prepared = try prepare(screen, options: options)
            return try LoomScreenBudget.measure(prepared.document, file: screen, scenario: prepared.scenario, repetitions: repetitions, prepareMs: \.prepareMs) {
                try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: prepared.scenario, options: prepared.options, recordCalls: false)
            }
        }
    }

    private struct DesktopScrollState: Equatable {
        let targetID: String
        let horizontal: Bool
        let offset: Double
    }

    static func contractTest(_ contractsFile: URL, options: Options) throws -> [String: Any] {
        let selected = try LoomHostProfileFile.loadContracts(contractsFile, selecting: options.component)
        let prelude = try options.prelude.map { try String(contentsOf: $0, encoding: .utf8) } ?? ""
        let reference = try options.reference.map { try String(contentsOf: $0, encoding: .utf8) }
        return try withHost(scale: options.scale) {
            try LoomContractTests.run(selected, prelude: prelude, reference: reference) { document in
                let screen = try Screen(document: document, title: "contract", size: CGSize(width: 400, height: 640), state: [:])
                return LoomContractHost(
                    runtime: screen.runtime,
                    update: {
                        screen.frame(screen.initialSize, scale: options.scale, time: 0)
                        screen.wakeForReading()
                    },
                    setOnEmit: { handler in
                        screen.emitted = handler.map { callback in
                            { name, args in
                                callback(name, args)
                                return true
                            }
                        }
                    }
                )
            }
        }
    }

    static func record(_ screen: URL, options: Options) throws -> [String: Any] {
        try LoomTestState.validateWidth(options.width, message: "Invalid width")
        return try withHost(scale: options.scale) {
            typealias Trace = LoomRecordingTrace<DesktopScrollState>
            let prepared = try prepare(screen, options: options)
            let trace = try Trace(document: prepared.document, seconds: Trace.defaultDurationSeconds, live: false)

            func scrollState(in session: DesktopTestScreen) -> DesktopScrollState? {
                guard let target = session.firstScrollable(includeHorizontal: true) else { return nil }
                let horizontal = target.kind == .hscroll
                let offset = Double(horizontal ? target.scrollOffset.x : target.scrollOffset.y)
                return DesktopScrollState(targetID: target.style.id, horizontal: horizontal, offset: offset)
            }

            func restoreScroll(_ saved: DesktopScrollState, in session: DesktopTestScreen) {
                let target = saved.targetID.isEmpty
                    ? session.firstScrollable(includeHorizontal: saved.horizontal)
                    : LoomInputLookup.element(id: saved.targetID, in: session.runtime.root)
                guard let target else { return }
                let current = Double(saved.horizontal ? target.scrollOffset.x : target.scrollOffset.y)
                let delta = saved.offset - current
                if abs(delta) > 0.001 {
                    session.scroll(target, by: delta)
                    session.update()
                }
            }

            let session = try DesktopTestScreen(
                prepared.document, registry: prepared.registry, scenario: prepared.scenario, options: prepared.options, recordCalls: false,
                onPrepare: { try trace.attach(to: $0) },
                onUpdate: { current in
                    guard trace.isAttached(to: current.runtime) else { return }
                    let rows = current.screen.elementInspector().inspectionTree(ElementInspectionQuery(limit: Trace.snapshotRowLimit))
                    trace.capture(size: current.screen.size, slots: current.runtime.slots, scroll: scrollState(in: current), scrollKey: nil, rows: rows)
                }
            )
            return try trace.recordScenario(session, width: options.width, step: options.step ?? -1, element: options.element, anonymize: options.anonymize, resize: { $0.resize(width: $1) }) { frame, state in
                var replayScenario = prepared.scenario
                (replayScenario.width, replayScenario.height) = (Double(frame.size.width), Double(frame.size.height))
                let replaySession = try DesktopTestScreen(prepared.document, registry: prepared.registry, scenario: replayScenario, options: prepared.options, recordCalls: false, initialState: state, stubActions: true, disableTimers: true)
                if let saved = frame.scroll { restoreScroll(saved, in: replaySession) }
                let inspector = replaySession.screen.elementInspector()
                return (inspector.inspectionTree(ElementInspectionQuery(limit: Trace.snapshotRowLimit)),
                        inspector.inspectionTree(ElementInspectionQuery(limit: Trace.detailTreeLimit, details: true, element: options.element, tokens: Trace.detailTreeTokens)))
            }
        }
    }

    static func previews(_ screen: URL?, variantsText: String, options: Options) throws -> [String: Any] {
        guard !active, renderFrame == nil else { throw Failure("a desktop test run is already active") }
        let variants = try LoomPreviewSheet.decodeVariants(variantsText), prelude = try Prelude.cached(options.prelude)
        let source: String, scenarios: LoomScenarioFile?, registry: LoomLibraries, baseOptions: Options
        if let screen {
            source = try String(contentsOf: screen, encoding: .utf8)
            scenarios = try LoomScenarioFile.load(beside: screen)
            registry = try LoomPortableCheck.fixtureRegistry(for: screen, base: prelude.libraries)
            baseOptions = options
        } else if let contractsFile = options.contracts, let componentName = options.component,
                  let contract = try LoomHostProfileFile.loadContracts(contractsFile, selecting: componentName)[componentName] {
            source = try LoomComponentContracts.probe(contract).0
            scenarios = nil
            registry = prelude.libraries
            var synthetic = try Options([contractsFile.path])
            synthetic.prelude = options.prelude
            baseOptions = synthetic
        } else {
            throw Failure("--previews requires a screen or --component with --contracts")
        }
        let candidates = try LoomPreviewSheet.candidates(variants, source: source, scenarios: scenarios, skins: [], edit: LoomPortableAST.apply)
        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("loom-previews-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        var compiled: [String: Document] = [:]
        return try LoomPreviewSheet.assemble(candidates, output: options.out, capture: { index, candidate, pixels in
            let document: Document
            if let cached = compiled[candidate.source] {
                document = cached
            } else {
                document = try screen.map { try Screen.compile($0, prelude: prelude, source: candidate.source, registry: registry) }
                    ?? LoomCompiler.compile(candidate.source, prelude: prelude.text, libraries: registry)
                compiled[candidate.source] = document
            }
            let size = try LoomTestState(candidate.scenario, for: document, registry: registry, recordCalls: false).size(for: document)
            guard PreviewSheetLayout.fits(size, scale: candidate.scale, after: pixels) else { throw Failure("Preview exceeds 16 megapixels or cannot render") }
            let tileURL = tempDir.appendingPathComponent("tile-\(index).png"), captureScale = max(1.0, Double(candidate.scale))
            var tileOptions = baseOptions
            (tileOptions.scale, tileOptions.isFixture) = (captureScale, true)
            var session: DesktopTestScreen?, rows: [[String: Any]] = [], captureError: Error?
            (GlassHost.capturing, PressFades.areInstant) = (true, true)
            renderFrame = { width, height, scale, _ in
                guard captureError == nil else { return }
                do {
                    if session == nil {
                        let created = try DesktopTestScreen(document, registry: registry, scenario: candidate.scenario, options: tileOptions, recordCalls: false)
                        try created.playScenario()
                        rows = created.screen.elementInspector().inspectionOfEverything()
                        session = created
                    }
                    session?.screen.frame(CGSize(width: Double(width), height: Double(height)), scale: Double(scale), time: session?.test.seconds ?? 0)
                } catch { captureError = error }
            }
            let ok = capture(tileURL, Float(size.width), Float(size.height), Float(captureScale))
            (renderFrame, GlassHost.capturing, PressFades.areInstant) = (nil, false, false)
            if let captureError { throw captureError }
            guard ok, FileManager.default.fileExists(atPath: tileURL.path) else { throw Failure("Preview exceeds 16 megapixels or cannot render") }
            let tilePixels = PreviewSheetLayout.Pixels(width: max(1, Int((size.width * candidate.scale).rounded())), height: max(1, Int((size.height * candidate.scale).rounded())))
            return LoomPreviewSheet.CapturedTile(image: tileURL, pixels: tilePixels, label: LoomPreviewSheet.tileLabel(for: candidate, size: size), rows: rows)
        }, compose: { tiles, layout in
            let sheetURL = tempDir.appendingPathComponent("sheet.png")
            var imageIDs: [UInt32] = [], sheetTypesetter: Typesetter?, sheetError: Error?
            defer { for id in imageIDs where id != 0 { loom_image_close(id) } }
            renderFrame = { width, height, _, _ in
                guard sheetError == nil else { return }
                do {
                    if imageIDs.isEmpty { imageIDs = tiles.map { loom_image_open($0.image.path) } }
                    if sheetTypesetter == nil {
                        sheetTypesetter = Typesetter(palette: try Palette(file: nil, name: "Night"), images: try Images(icons: nil, media: nil))
                    }
                    loom_quad(0, 0, width, height, 0, 0, 0, 0, Ink(0.14, 0.14, 0.14, 1).packed, 0, 0)
                    let canvas = Canvas.empty, face = Face(family: "", size: 12, weight: 500), white = Ink(1, 1, 1, 1)
                    for (index, tile) in tiles.enumerated() {
                        let labelRect = layout.topDownLabel(index)
                        if let block = sheetTypesetter?.oneLine(tile.label, face, white, width: Double(labelRect.width)) {
                            canvas.text(block, x: Double(labelRect.minX), y: Double(labelRect.minY), width: Double(labelRect.width), align: .start)
                        }
                        let picRect = layout.topDownPicture(index), id = index < imageIDs.count ? imageIDs[index] : 0
                        if id != 0 {
                            _ = loom_image_paint(id, 0, Float(picRect.minX), Float(picRect.minY), Float(picRect.width), Float(picRect.height),
                                                 Float(picRect.minX), Float(picRect.minY), Float(picRect.width), Float(picRect.height), 0, 0, 0, 0, 0, 1, 1)
                        }
                    }
                } catch { sheetError = error }
            }
            let captured = capture(sheetURL, Float(layout.width), Float(layout.height), 1)
            renderFrame = nil
            if let sheetError { throw sheetError }
            return captured ? (try? Data(contentsOf: sheetURL)) : nil
        })
    }
}

private final class DesktopTestScreen: LoomTestScreen {
    let test: LoomTestState
    let screen: Screen
    let scale: Double
    let prepareMs: Double
    private var currentSize: CGSize
    private let onUpdate: ((DesktopTestScreen) -> Void)?
    var runtime: LoomRustSession { screen.runtime }

    init(
        _ document: Document,
        registry: LoomLibraries,
        scenario: LoomScenario,
        options: Options,
        moves: Bool = false,
        diagnostics: LoomDiagnostics? = nil,
        recordCalls: Bool = true,
        profiler: LoomProfiler? = nil,
        initialState: [String: Value] = [:],
        stubActions: Bool = false,
        disableTimers: Bool = false,
        onPrepare: ((LoomRustSession) throws -> Void)? = nil,
        onUpdate: ((DesktopTestScreen) -> Void)? = nil
    ) throws {
        let start = ContinuousClock.now
        let test = try LoomTestState(scenario, for: document, registry: registry, recordCalls: recordCalls)
        self.test = test
        self.onUpdate = onUpdate
        scale = options.scale
        var settings = options
        settings.size = test.size(for: document)
        var values = Scenario()
        (values.state, values.strings, values.theme, values.direction) = (scenario.state, scenario.strings, scenario.theme, scenario.direction)
        var prepareError: Error?
        let fixture = Screen.Fixture(
            document: document,
            scenario: values,
            registry: registry,
            libraries: { base in
                let resolved = test.libraries(base, for: document)
                if stubActions { LoomTestState.stubActions(in: resolved, for: document, registry: registry) }
                return resolved
            },
            prepare: { runtime in
                if disableTimers {
                    test.disableTimers(on: runtime)
                } else {
                    test.installClocks(on: runtime)
                }
                if let onPrepare {
                    do { try onPrepare(runtime) } catch { prepareError = error }
                }
            },
            diagnostics: diagnostics,
            profiler: profiler,
            keepsSizeSlots: true, moves: moves && !LoomStandardLibrary.reduceMotion
        )
        screen = try Screen(settings, state: initialState, fixture: fixture)
        currentSize = screen.initialSize
        screen.clock.uptime = { test.seconds }
        screen.emitted = { name, args in
            test.record(name, args)
            return true
        }
        prepareMs = (.now - start) / .milliseconds(1)
        update()
        if let prepareError { throw prepareError }
    }

    func update() {
        screen.frame(currentSize, scale: scale, time: test.seconds)
        screen.wakeForReading()
        onUpdate?(self)
    }

    func resize(width: Double) {
        currentSize = CGSize(width: width, height: currentSize.height)
        update()
    }

    func settle() {
        _ = RunLoop.current.run(mode: .default, before: .distantPast)
        update()
    }

    private static let advice = LoomElementReach.Advice(outside: "scroll to it with scroll(…) or set width and height in the mock file",
                                                        clipped: "scroll to it with scroll(…, id:)")

    func pinShift(_ element: Element) -> CGFloat { screen.pinShift(element) }
    func isVisible(_ element: Element) -> Bool { screen.reach(element).isVisible }
    func hiddenReason(_ element: Element) -> String? { screen.reach(element).hiddenReason(Self.advice) }
    func tapProblem(_ element: Element) -> String? { screen.reach(element).tapProblem(Self.advice, responds: Screen.interactive) }

    func tap(_ element: Element, at local: CGPoint?) -> Bool {
        guard isVisible(element) else { return false }
        if element.kind == .button && element.style.disabled || screen.isBusy(element) { return true }
        guard Screen.interactive(element) else { return element.style.disabled }
        let point = local ?? CGPoint(x: element.frame.width / 2, y: element.frame.height / 2)
        screen.activate(element, point, screen.window(element).apply(point), 0)
        return true
    }

    func enter(_ text: String, into element: Element) -> Bool {
        if !element.style.secretField.isEmpty { return screen.type(text, intoSecretField: element) }
        return runtime.write(.string(element.style.text + text), to: element)
    }

    func scroll(_ element: Element, by distance: Double) { _ = screen.scrollFixture(element, by: distance) }

    func openMenu(of element: Element, at local: CGPoint?) -> Bool { screen.openMenu(of: element, at: local) }

    func focus(on element: Element) { screen.focus(on: element) }

    func press(_ key: String) -> Bool { screen.press(key) }

    func select(_ index: Int, in element: Element) -> Bool { screen.select(index, in: element) }

    func move(_ element: Element, to index: Int) -> String? { screen.move(element, to: index) }
}
#endif

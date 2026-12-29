import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class UserPreludeTests: XCTestCase {
    final class Counter {
        private let lock = NSLock()
        private var main = 0
        private var background = 0
        func record() {
            lock.withLock { if Thread.isMainThread { main += 1 } else { background += 1 } }
        }
        var counts: (main: Int, background: Int) { lock.withLock { (main, background) } }
    }

    let key = Data((0..<32).map { UInt8(truncatingIfNeeded: $0 &* 11 &+ 5) })
    let prelude = """
    let pageInset = 20
    let rowInset = 14
    component Inset() { VStack(spacing: 0) { content }.padding(h: pageInset) }
    """
    var sources: [String: String] = [:]
    var servedSources: [String: String] = [:]
    var served: [String: String] = [:]
    var unavailable = false
    var providerCalls = 0
    var directory: URL!
    var cacheDirectory: URL!
    let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)
    let counter = Counter()

    override func setUp() {
        super.setUp()
        sources = [
            "settings.main": "state on = false\nText(pageInset)",
            "settings.rows": "state query = \"\"\nInset { Text(rowInset) }",
            "settings.locked": "Text(pageInset)",
            "pay.sheet": "meta sensitive = true\nText(pageInset)",
            "player": "import host\nstate on = false\nText(pageInset).onTap { host.logout() }",
        ]
        servedSources = sources
        served = [:]
        unavailable = false
        providerCalls = 0
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("loom-user-prelude-\(UUID().uuidString)")
        directory = root.appendingPathComponent("overrides")
        cacheDirectory = root.appendingPathComponent("cache")
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let counter = self.counter
        LoomCompilation.compile = { source, prelude, libraries, trust in
            counter.record()
            return try LoomCompilation.inProcess(source, prelude: prelude, libraries: libraries, trust: trust, modules: nil, sourceID: nil, moduleParseCache: nil, shaderError: { _ in nil })
        }
        LoomCompilation.compileWithModules = { source, prelude, libraries, trust, modules, sourceID in
            counter.record()
            return try LoomCompilation.inProcess(source, prelude: prelude, libraries: libraries, trust: trust, modules: modules, sourceID: sourceID, moduleParseCache: nil, shaderError: { _ in nil })
        }
        LoomScreenResolver.lockedScreen = { $0 == "settings.locked" }
    }

    override func tearDown() {
        (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers
        (LoomScreenResolver.lockedScreen, LoomScreenResolver.activeSkin) = (nil, nil)
        try? FileManager.default.removeItem(at: directory.deletingLastPathComponent())
        super.tearDown()
    }

    static func libraries() -> LoomLibraries {
        let libraries = LoomLibraries([
            LoomLibrary(name: "host", summary: "Test host", functions: [
                LoomFunction("search", ["query"], kind: .action, access: .app, summary: "Searches for the query."),
                LoomFunction("share", ["text"], kind: .action, access: .app, summary: "Shares the text."),
                LoomFunction("logout", kind: .action, access: .app, sensitive: .signIn, summary: "Signs out."),
            ]),
            LoomLibrary(name: "pay", summary: "Payments", sensitive: .money, functions: [
                LoomFunction("send", ["amount"], kind: .action, access: .app, summary: "Sends Stars."),
            ]),
        ])
        for name in ["host.search", "host.share", "host.logout", "pay.send"] {
            libraries.implementAction(name) { _, _ in }
        }
        return libraries
    }

    func resolver(_ store: LoomUserPrelude? = nil) -> LoomScreenResolver {
        var resolver = LoomScreenResolver(directory: directory, prelude: self.prelude, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        resolver.libraries = Self.libraries()
        resolver.grantsAppAccess = true
        resolver.userPrelude = store
        return resolver
    }

    func bundled(_ id: String) throws -> Document {
        try LoomCompiler.compile(servedSources[id] ?? "Text(\"missing\")", prelude: prelude, libraries: Self.libraries(), trust: .app)
    }

    func screens() -> [LoomUserPrelude.Screen]? {
        providerCalls += 1
        guard !unavailable else { return nil }
        return sources.keys.sorted().map { id in
            LoomUserPrelude.Screen(id: id, servedKey: served[id] ?? "", source: { [weak self] in self?.sources[id].map { Data($0.utf8) } })
        }
    }

    func install(_ store: LoomUserPrelude, abi: String = "abi-1", cache: Bool = true, waits: Bool = true, warm: Bool = true, signer: LoomOverrideSigner? = nil,
                 bundled: (folder: URL, build: String)? = nil, screens: ((@escaping ([LoomUserPrelude.Screen]?) -> Void) -> Void)? = nil) -> LoomScreenResolver {
        var resolver = resolver(store)
        if let signer { resolver.signer = signer }
        let folder: URL? = cache ? cacheDirectory : nil
        store.install(resolver: resolver, abi: abi, cacheDirectory: folder, servedKey: { [weak self] in self?.served[$0] ?? "" },
                      screens: screens ?? { [weak self] completion in completion(self?.screens()) }, warm: warm, bundled: bundled)
        if waits { XCTAssertTrue(store.waitUntilIdle()) }
        return resolver
    }

    func installed(components: String? = "let pageInset = 40") throws -> (LoomUserPrelude, LoomScreenResolver) {
        try components.map(writeComponents)
        let store = LoomUserPrelude()
        return (store, install(store))
    }

    func settle(_ store: LoomUserPrelude, line: UInt = #line, after change: (LoomUserPrelude) -> Void) {
        change(store)
        XCTAssertTrue(store.waitUntilIdle(), line: line)
    }

    func text(_ document: Document) -> String? {
        var found: String?
        let root = LoomTestPage(document: document).root
        root?.forEachDescendant { if found == nil, $0.kind == .text { found = $0.style.text } }
        return found ?? root?.style.text
    }

    func writeComponents(_ source: String) throws {
        try resolver().writeComponents(source)
    }

    func testOnlyCompilingAnOverrideNeedsThePrelude() throws {
        var requests = 0
        func load() -> String? {
            requests += 1
            return nil
        }
        let resolver = LoomScreenResolver(directory: nil, prelude: load())
        _ = resolver.resolve(id: "title", bundled: try LoomCompiler.compile("Text(1)"))
        XCTAssertEqual(requests, 0)
        _ = try resolver.compileOverride(id: "title", data: Data("Text(2)".utf8))
        XCTAssertEqual(requests, 1)
    }

    func testAChangedModuleReplacesTheDecodedScreen() throws {
        try writeComponents("let pageInset = 30")
        let folder = directory.deletingLastPathComponent().appendingPathComponent("served")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let module = folder.appendingPathComponent("row.loom")
        try "component FeedRow() { Text(\"Old\") }".write(to: module, atomically: true, encoding: .utf8)
        let screen = "import \"./row.loom\"\nVStack {\n    FeedRow()\n    Text(pageInset)\n}"
        let sourceID = folder.standardizedFileURL.resolvingSymlinksInPath().appendingPathComponent("news.home.loom").path
        let modules = LoomModules.fileResolver(root: folder)
        let store = LoomUserPrelude()
        let resolver = install(store, screens: { $0([LoomUserPrelude.Screen(id: "news.home", sourceID: sourceID, modules: modules, source: { Data(screen.utf8) })]) })
        let bundled = try LoomCompilation.document(screen, prelude: prelude, libraries: Self.libraries(), trust: .app, modules: modules, sourceID: sourceID)
        XCTAssertEqual(text(resolver.resolve(id: "news.home", bundled: bundled).0), "Old")

        try "component FeedRow() { Text(\"New\") }".write(to: module, atomically: true, encoding: .utf8)
        settle(store) { $0.refresh() }
        XCTAssertEqual(text(resolver.resolve(id: "news.home", bundled: bundled).0), "New")
    }

    func testWithoutComponentsNothingIsReadOrCompiledAndResolveIsUnchanged() throws {
        let (store, resolver) = try installed(components: nil)
        settle(store) { $0.refresh() }
        XCTAssertFalse(store.isActive)
        XCTAssertEqual(providerCalls, 0, "no screen source is read without a user prelude")
        XCTAssertEqual(store.sourceRequests, 0)
        XCTAssertEqual(store.compiles, 0)
        XCTAssertEqual(counter.counts.main + counter.counts.background, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: cacheDirectory.path), "nothing is written to the cache")
        var evaluated = 0
        let lazy = LoomUserPrelude()
        lazy.install(resolver: self.resolver(lazy), abi: { evaluated += 1; return "abi" }(), cacheDirectory: { evaluated += 1; return nil }(), servedKey: { _ in "" }, screens: { _ in evaluated += 1 })
        XCTAssertTrue(lazy.waitUntilIdle())
        XCTAssertEqual(evaluated, 0, "the host's ABI, cache folder and screen list are never asked for")
        for id in ["settings.main", "settings.rows", "player"] {
            let bundled = try bundled(id)
            let (document, origin) = resolver.resolve(id: id, bundled: bundled)
            XCTAssertEqual(origin, .bundled)
            XCTAssertEqual(document, bundled)
            XCTAssertEqual(store.status(id: id), .inactive)
        }
        let plain = self.resolver()
        let bundled = try bundled("settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).0, plain.resolve(id: "settings.main", bundled: bundled).0)
    }

    func testSkinPreludeExcludesLockedAndSensitiveDocumentsFromCache() throws {
        let store = LoomUserPrelude()
        activateSkin(inset: 33, isLocked: { $0 == "player" })
        let resolver = install(store)
        XCTAssertEqual(store.compiles, 2)
        XCTAssertEqual(counter.counts.background, 4, "each screen the skin may change also compiles with the base prelude to see whether it does")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path).filter { $0.hasSuffix(".loomc") }.count, 2)
        for id in ["settings.locked", "pay.sheet", "player"] {
            XCTAssertEqual(store.status(id: id), .inactive, id)
            let original = try bundled(id)
            let (document, origin) = resolver.resolve(id: id, bundled: original)
            XCTAssertEqual(origin, .bundled, id)
            XCTAssertEqual(document, original, id)
        }
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "33")
    }

    func testOnlyScreensThatUseWhatTheSkinChangesRecompile() throws {
        let store = LoomUserPrelude()
        var summary: LoomUserPrelude.Summary?
        store.onWarm = { summary = $0 }
        activateSkin(prelude + "\ncomponent Inset() { VStack(spacing: 0) { content }.padding(h: 3) }")
        let resolver = install(store)
        XCTAssertEqual(store.compiles, 1)
        XCTAssertEqual(summary?.unaffected, 2)
        for id in ["settings.main", "player"] {
            let original = try bundled(id)
            let (document, origin) = resolver.resolve(id: id, bundled: original)
            XCTAssertEqual(origin, .bundled, id)
            XCTAssertEqual(document, original, id)
            XCTAssertEqual(store.status(id: id), .applied, id)
        }
        let rows = try bundled("settings.rows")
        let (recompiled, origin) = resolver.resolve(id: "settings.rows", bundled: rows)
        XCTAssertEqual(origin, .userPrelude(skinFile))
        XCTAssertNotEqual(recompiled, rows)
        XCTAssertEqual(store.status(id: "pay.sheet"), .inactive)
    }

    func testProtectedScreensTakeOnlyTheProtectedPreludeOfAnOfficialSkin() throws {
        sources["alerts.modal"] = "Text(pageInset)"
        servedSources = sources
        let official = skin(protected: prelude.replacingOccurrences(of: "20", with: "44"), inset: 33, file: "desk", isProtected: { $0.hasPrefix("alerts.") })
        LoomScreenResolver.activeSkin = { official }
        let resolver = install(LoomUserPrelude())
        XCTAssertEqual(text(resolver.resolve(id: "alerts.modal", bundled: try bundled("alerts.modal")).0), "44")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "33")
        let locked = resolver.resolve(id: "settings.locked", bundled: try bundled("settings.locked"))
        XCTAssertEqual(text(locked.0), "44", "a locked screen takes the official skin's protected components, like a protected one")
        XCTAssertEqual(locked.1, .userPrelude(official.source))
        XCTAssertEqual(resolver.resolve(id: "pay.sheet", bundled: try bundled("pay.sheet")).1, .bundled, "a sensitive screen never takes a skin")

        activateSkin(inset: 33, isProtected: { $0.hasPrefix("alerts.") })
        let store = LoomUserPrelude()
        let plain = install(store)
        for id in ["alerts.modal", "settings.locked"] {
            XCTAssertEqual(store.status(id: id), .inactive, id)
            let original = try bundled(id)
            XCTAssertEqual(plain.resolve(id: id, bundled: original).0, original, id)
        }

        try writeComponents("let pageInset = 40")
        LoomScreenResolver.activeSkin = { official }
        let users = LoomUserPrelude()
        let withComponents = install(users)
        let original = try bundled("settings.locked")
        XCTAssertEqual(withComponents.resolve(id: "settings.locked", bundled: original).0, original, "user components never reach a locked screen, whatever the skin")
        XCTAssertEqual(users.status(id: "settings.locked"), .inactive)
    }

    func testSkinLayoutCannotInjectExpressionsIntoAnAppDocument() throws {
        let original = "component Tile() { Text(1) }"
        for body in ["Text(secret)", "Text(1).onTap { host.logout() }", "VStack { BuiltIn() }.padding(h: secret)",
                     "VStack { BuiltIn() }.padding(h: host.read())", "VStack { BuiltIn() }.opacity(0)",
                     "VStack { BuiltIn() }.padding(h: 61)", "slot action(1)", "BuiltIn() } on load() { host.logout()"] {
            XCTAssertThrowsError(try LoomComponentLayout.replacement("component Tile() { \(body) }", for: original), body)
        }
        let layout = try LoomComponentLayout.replacement("component Tile() { VStack { BuiltIn() }.padding(h: 2) } // host.logout()", for: original)
        XCTAssertFalse(layout.contains("host"))
        let result = try LoomCompiler.compile("import host\nstate secret = 42\nTile()", prelude: layout, libraries: Self.libraries(), trust: .app)
        XCTAssertTrue(result.functions.isEmpty)
        XCTAssertEqual(text(result), "1")
    }

    func testSkinSwitchCachesEachPreludeAndPreservesUserOverrides() throws {
        let (store, resolver) = try installed(components: nil)
        let baseline = try bundled("settings.main")
        func apply(_ inset: Int) {
            activateSkin(inset: inset, isLocked: { $0 == "player" })
            settle(store) { $0.componentsChanged() }
        }
        apply(23)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: baseline).0), "23")
        for id in ["settings.locked", "pay.sheet", "player"] {
            XCTAssertEqual(resolver.resolve(id: id, bundled: try bundled(id)).1, .bundled)
        }
        apply(16)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: baseline).0), "16")
        let count = store.compiles
        apply(23)
        XCTAssertEqual(store.compiles, count)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: baseline).0), "23")
        try writeComponents("let pageInset = 35")
        settle(store) { $0.componentsChanged() }
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: baseline).0), "35")
        try FileManager.default.removeItem(at: componentsFile)
        LoomScreenResolver.activeSkin = nil
        settle(store) { $0.componentsChanged() }
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: baseline).0, baseline)
        XCTAssertFalse(store.isActive)
    }

    func testAConstantOverrideRecompilesTheScreenWithTheNewValue() throws {
        let (store, resolver) = try installed()
        let bundled = try bundled("settings.main")
        XCTAssertEqual(text(bundled), "20")
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertEqual(origin, .userPrelude(componentsFile))
        XCTAssertEqual(text(document), "40")
        XCTAssertEqual(store.status(id: "settings.main"), .applied)

        let rows = try self.bundled("settings.rows")
        let (recompiledRows, rowsOrigin) = resolver.resolve(id: "settings.rows", bundled: rows)
        XCTAssertEqual(rowsOrigin, .userPrelude(componentsFile))
        XCTAssertEqual(text(recompiledRows), "14", "an untouched constant keeps its value")
        XCTAssertNotEqual(recompiledRows, rows, "the prelude component Inset now pads by 40")
        XCTAssertTrue(origin.isUserChange)
    }

    func testLockedAndSensitiveScreensAreUnchanged() throws {
        let (store, resolver) = try installed()
        for id in ["settings.locked", "pay.sheet"] {
            let bundled = try bundled(id)
            let (document, origin) = resolver.resolve(id: id, bundled: bundled)
            XCTAssertEqual(origin, .bundled, id)
            XCTAssertEqual(document, bundled, id)
            XCTAssertEqual(text(document), "20", id)
            XCTAssertEqual(store.status(id: id), .inactive, id)
        }
        XCTAssertEqual(store.compiles, 4, "the three eligible screens and the sensitive one compile; locked screens never do, and the resolver refuses the sensitive one when it is shown")
    }

    func testFailuresShowTheServedScreenWithTheReason() throws {
        sources["settings.rows"] = "state query = \"\"\nInset { Text(rowInset) "
        let (store, resolver) = try installed()

        let player = try bundled("player")
        let (shown, origin) = resolver.resolve(id: "player", bundled: player)
        XCTAssertEqual(shown, player)
        guard case let .userPreludeFallback(url, reason) = origin else { return XCTFail("\(origin)") }
        XCTAssertEqual(url, componentsFile)
        XCTAssertTrue(reason.contains("host.logout"), reason)
        XCTAssertEqual(store.status(id: "player"), .fallback(reason))

        let rows = try bundled("settings.rows")
        guard case let .userPreludeFallback(_, broken) = resolver.resolve(id: "settings.rows", bundled: rows).1 else { return XCTFail() }
        XCTAssertFalse(broken.isEmpty)
        XCTAssertEqual(resolver.resolve(id: "settings.rows", bundled: rows).0, rows)

        sources["settings.main"] = nil
        let main = try bundled("settings.main")
        let missingSource = LoomUserPrelude()
        let other = install(missingSource, cache: false)
        XCTAssertEqual(other.resolve(id: "settings.main", bundled: main).1, .userPreludeFallback(componentsFile, LoomUserPrelude.waitingReason), "a screen the host lists no source for keeps waiting")

        unavailable = true
        let noSources = LoomUserPrelude()
        let third = install(noSources, cache: false)
        XCTAssertEqual(third.resolve(id: "settings.rows", bundled: rows).1, .userPreludeFallback(componentsFile, LoomUserPrelude.sourcesUnavailableReason))
    }

    func testACompilerRestartIsRetriedAfterEarlierRetriesRanOut() throws {
        try writeComponents("let pageInset = 40")
        sources = ["settings.main": "state on = false\nText(pageInset)"]
        let installed = LoomCompilation.compile
        let lock = NSLock()
        var failures = 4
        LoomCompilation.compile = { source, prelude, libraries, trust in
            let down = lock.withLock { defer { failures -= 1 }; return failures > 0 }
            if down { throw LoomCompilation.Failure(message: "the Loom compiler service is restarting", transient: true) }
            return try installed(source, prelude, libraries, trust)
        }
        let store = LoomUserPrelude()
        store.retryDelay = 0.01
        _ = install(store)
        XCTAssertEqual(store.status(id: "settings.main"), .waiting(LoomUserPrelude.waitingReason))
        settle(store) { $0.refresh() }
        XCTAssertEqual(store.status(id: "settings.main"), .applied)
        served["settings.main"] = "update-1"
        sources["settings.main"] = "state on = false\nText(pageInset * 2)"
        lock.withLock { failures = 1 }
        settle(store) { $0.refresh() }
        XCTAssertEqual(store.status(id: "settings.main"), .applied)
    }

    func testABrokenContractIsCaughtWhenTheScreenIsShown() throws {
        sources["settings.rows"] = "Inset { Text(rowInset) }"
        let (store, resolver) = try installed()
        let rows = try bundled("settings.rows")
        let (document, origin) = resolver.resolve(id: "settings.rows", bundled: rows)
        XCTAssertEqual(document, rows)
        XCTAssertEqual(origin, .userPreludeFallback(componentsFile, "missing state: query"))
    }

    func testAMissingSourceFallsBackWithTheReason() throws {
        try writeComponents("let pageInset = 40")
        let resolver = install(LoomUserPrelude(), cache: false, screens: { $0([LoomUserPrelude.Screen(id: "settings.main", source: { nil })]) })
        let bundled = try bundled("settings.main")
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertEqual(document, bundled)
        XCTAssertEqual(origin, .userPreludeFallback(componentsFile, LoomUserPrelude.noSourceReason))
    }

    func testAnOverrideStillWinsOverTheRecompiledScreen() throws {
        let (store, resolver) = try installed()
        try resolver.writeOverride(id: "settings.main", source: "state on = false\nText(\"mine \\(pageInset)\")")
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: try bundled("settings.main"))
        XCTAssertEqual(origin, .override(directory.appendingPathComponent("settings.main.loom")))
        XCTAssertEqual(text(document), "mine 40", "the override compiles with the user prelude too")
        try resolver.removeOverride(id: "settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).1, .userPrelude(componentsFile))
    }

    func testTheCacheSurvivesARestartAndFollowsThePreludeAndTheSource() throws {
        try writeComponents("let pageInset = 40")
        let first = LoomUserPrelude()
        _ = install(first)
        XCTAssertEqual(first.compiles, 4)

        let restarted = LoomUserPrelude()
        let resolver = install(restarted)
        XCTAssertEqual(restarted.compiles, 0, "a restart reuses the signed compiled copies")
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: try bundled("settings.main"))
        XCTAssertEqual(origin, .userPrelude(componentsFile))
        XCTAssertEqual(text(document), "40")
        XCTAssertEqual(restarted.status(id: "player"), first.status(id: "player"), "remembered failures are cached too")

        try writeComponents("let pageInset = 30")
        settle(restarted) { $0.componentsChanged() }
        XCTAssertEqual(restarted.compiles, 4, "a new prelude compiles every eligible screen again")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "30")

        sources["settings.main"] = "state on = false\nText(pageInset + 1)"
        settle(restarted) { $0.refresh() }
        XCTAssertEqual(restarted.compiles, 5, "a changed source compiles only that screen")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "31")

        let newBuild = LoomUserPrelude()
        _ = install(newBuild, abi: "abi-2")
        XCTAssertEqual(newBuild.compiles, 4, "another ABI never reuses compiled copies")
        let names = try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path).filter { $0.hasSuffix(".loomc") }
        XCTAssertEqual(names.count, 4, "a full warm-up removes copies nothing refers to")
    }

    func testATamperedCacheEntryIsNeverLoaded() throws {
        try writeComponents("let pageInset = 40")
        _ = install(LoomUserPrelude())
        for name in try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path) where name.hasSuffix(".loomc") {
            let url = cacheDirectory.appendingPathComponent(name)
            var data = try Data(contentsOf: url)
            data.append(0)
            try data.write(to: url)
        }
        let restarted = LoomUserPrelude()
        let resolver = install(restarted)
        XCTAssertEqual(restarted.compiles, 4, "a changed copy fails its signature and compiles again")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "40")
    }

    func testASignedCopyThatNoLongerDecodesIsCompiledAgain() throws {
        let (store, resolver) = try installed()
        for name in try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path) where name.hasSuffix(".loomc") {
            let url = cacheDirectory.appendingPathComponent(name)
            let body = try XCTUnwrap(LoomUserPrelude.readCache(url, signer: LoomOverrideSigner { [key] in key })).body
            let stale = try Data(contentsOf: url).dropLast(body.count) + Data("not a document".utf8)
            try stale.write(to: url)
            try LoomOverrideSigner.encode(LoomOverrideSigner.mac(key: key, fileName: name, data: stale)).write(to: LoomScreenResolver.signatureURL(url))
        }
        let bundled = try bundled("settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.missingReason))
        XCTAssertTrue(store.waitUntilIdle())
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertEqual(origin, .userPrelude(componentsFile), "a copy the engine can't read any more is dropped and compiled again")
        XCTAssertEqual(text(document), "40")
        XCTAssertEqual(store.compiles, 5)
    }

    func testARepairedCopyReloadsTheScreenThatShowedTheServedOne() throws {
        let (store, resolver) = try installed()
        for name in try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path) where name.hasSuffix(".loomc") {
            try FileManager.default.removeItem(at: cacheDirectory.appendingPathComponent(name))
        }
        let lock = NSLock()
        var delivered: Set<String> = []
        store.deliver = { ids in lock.withLock { delivered.formUnion(ids) } }
        let bundled = try bundled("settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.missingReason))
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(lock.withLock { delivered }, ["settings.main"])
    }

    func testWithoutAnInstallKeyCopiesAreSignedForThisSessionOnly() throws {
        try LoomScreenResolver(directory: directory, prelude: self.prelude).writeComponents("let pageInset = 40")
        func keyless(_ store: LoomUserPrelude) -> LoomScreenResolver {
            var resolver = LoomScreenResolver(directory: directory, prelude: self.prelude, signer: LoomOverrideSigner { nil })
            resolver.libraries = Self.libraries()
            resolver.grantsAppAccess = true
            resolver.userPrelude = store
            let folder = cacheDirectory
            store.install(resolver: resolver, abi: "abi-1", cacheDirectory: folder, servedKey: { _ in "" }, screens: { [weak self] completion in completion(self?.screens()) })
            XCTAssertTrue(store.waitUntilIdle())
            return resolver
        }
        let store = LoomUserPrelude()
        let resolver = keyless(store)
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: try bundled("settings.main"))
        XCTAssertEqual(origin, .userPrelude(componentsFile))
        XCTAssertEqual(text(document), "40")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path).filter { $0.hasSuffix(".loomc") }.count, 4, "compiled copies stay on disk, not in memory")
        let restarted = LoomUserPrelude()
        _ = keyless(restarted)
        XCTAssertEqual(restarted.compiles, 4, "another session can't verify them, so it compiles again")
    }

    func testTheWarmUpReadsOnlyTheHeaderAndInternsNoShapes() throws {
        let source = "import host\nstate data = [\"zzUserPreludeA\": 1, \"zzUserPreludeB\": 2]\nText(\"\\(data.zzUserPreludeA)\").onTap { host.logout() }"
        var bytes = [UInt8](try LoomCompiler.compile(source, libraries: Self.libraries(), trust: .app).encoded())
        let from = Array("zzUserPrelude".utf8), to = Array("zyUserPrelude".utf8)
        var index = 0
        while index + from.count <= bytes.count {
            if Array(bytes[index..<index + from.count]) == from { bytes.replaceSubrange(index..<index + from.count, with: to) }
            index += 1
        }
        let data = Data(bytes)
        let before = LoomShape.of(sorted: ["zzProbeBefore"]).id
        let summary = try Document.summary(of: data, limits: .bundled)
        XCTAssertEqual(LoomShape.of(sorted: ["zzProbeAfter"]).id, before + 1, "reading the header interns none of the document's record shapes")
        let decoded = try Document(data: data, limits: .bundled)
        XCTAssertEqual(LoomShape.of(sorted: ["zzProbeLast"]).id, before + 3, "a full decode interns them")
        XCTAssertEqual(summary.state, decoded.state.map { $0.name })
        XCTAssertEqual(summary.functions, decoded.functions)
        XCTAssertEqual(summary.title, decoded.title)
        let libraries = Self.libraries().refusingSensitive()
        XCTAssertEqual(libraries.violation(functionNames: summary.functions, trust: .app), libraries.violation(decoded, trust: .app))
        XCTAssertNotNil(libraries.violation(functionNames: summary.functions, trust: .app))
    }

    func testResolveNeverCompilesOnTheCallingThread() throws {
        try writeComponents("let pageInset = 40")
        let store = LoomUserPrelude()
        let bundled = try bundled("settings.main")
        let gate = DispatchSemaphore(value: 0)
        let resolver = install(store, waits: false, screens: { [weak self] completion in
            let list = self?.screens()
            DispatchQueue.global().async {
                gate.wait()
                completion(list)
            }
        })
        let deadline = Date().addingTimeInterval(5)
        while !store.isActive && Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.01)) }
        for _ in 0..<3 {
            XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.waitingReason), "until it is warm, the served screen shows")
        }
        XCTAssertEqual(counter.counts.main, 0)
        gate.signal()
        XCTAssertTrue(store.waitUntilIdle())
        for _ in 0..<3 {
            XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPrelude(componentsFile))
        }
        XCTAssertEqual(counter.counts.main, 0, "resolve only decodes the compiled copy")
        XCTAssertEqual(counter.counts.background, 4)
    }

    func testAnOpenedScreenDoesNotWaitForTheScreensBeforeIt() throws {
        try writeComponents("let pageInset = 40")
        let store = LoomUserPrelude(), reached = DispatchSemaphore(value: 0), gate = DispatchSemaphore(value: 0)
        let compile = LoomCompilation.compile, slow = ["a.first", "b.one", "b.two", "b.three", "b.four"]
        LoomCompilation.compile = { source, prelude, libraries, trust in
            if source.contains("slow") {
                reached.signal()
                gate.wait()
            }
            return try compile(source, prelude, libraries, trust)
        }
        for id in slow { sources[id] = "Text(\"slow \\(pageInset)\")" }
        servedSources = sources
        var delivered: [String] = [], subscribed: Set<String> = []
        let lock = NSLock()
        store.deliver = { ids in lock.withLock { delivered += ids.intersection(subscribed) } }
        store.openingBudget = 10
        let resolver = install(store, waits: false), main = try bundled("settings.main")
        XCTAssertEqual(reached.wait(timeout: .now() + 10), .success)
        let waiting = LoomScreenOrigin.userPreludeFallback(componentsFile, LoomUserPrelude.waitingReason)
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main).1, waiting, "a lookup that opens nothing doesn't wait")
        let elsewhere = expectation(description: "another thread")
        Thread.detachNewThread {
            XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main, opening: true).1, waiting, "nor does another thread")
            elsewhere.fulfill()
        }
        wait(for: [elsewhere], timeout: 10)
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: main, opening: true)
        XCTAssertEqual(origin, .userPrelude(componentsFile), "the queue stands at another screen")
        XCTAssertEqual(text(document), "40")
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))

        store.openingBudget = 0.4
        let pages = try slow.dropFirst().map { ($0, try bundled($0)) }, started = Date()
        for (id, page) in pages { XCTAssertEqual(resolver.resolve(id: id, bundled: page, opening: id == "b.one").1, waiting) }
        XCTAssertGreaterThan(Date().timeIntervalSince(started), 0.35)
        XCTAssertLessThan(Date().timeIntervalSince(started), 1.2, "the documents of one turn share one limit")
        for _ in slow { gate.signal() }
        let end = Date(timeIntervalSinceNow: 10)
        while pages.contains(where: { store.status(id: $0.0) != .applied }), Date() < end { Thread.sleep(forTimeInterval: 0.01) }
        lock.withLock { subscribed = Set(slow) }
        XCTAssertTrue(store.waitUntilIdle())
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        XCTAssertTrue(Set(delivered).isSuperset(of: slow.dropFirst()), "\(delivered)")
        for (id, page) in pages { XCTAssertEqual(resolver.resolve(id: id, bundled: page).1, .userPrelude(componentsFile), id) }
        XCTAssertEqual(counter.counts.main, 0)
    }

    func testAServedScreenChangeCompilesThatScreenAgain() throws {
        let (store, resolver) = try installed()
        served["settings.main"] = "update-1"
        sources["settings.main"] = "state on = false\nText(pageInset * 2)"
        let bundled = try bundled("settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.changedReason))
        XCTAssertTrue(store.waitUntilIdle())
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertEqual(origin, .userPrelude(componentsFile))
        XCTAssertEqual(text(document), "80")
        XCTAssertEqual(store.compiles, 5)
    }

    func testOpeningAChangedScreenKeepsTheRestOfTheWarmUp() throws {
        let ids = (10..<40).map { "page.n\($0)" }, gate = DispatchSemaphore(value: 0), compile = LoomCompilation.compile
        for id in ids { sources[id] = "Text(pageInset)" }
        let (store, resolver) = try installed(), page = try bundled("page")
        for id in ids { (sources[id], served[id]) = ("Text(pageInset * 2)", "update-1") }
        LoomCompilation.compile = { source, prelude, libraries, trust in
            gate.wait()
            gate.signal()
            return try compile(source, prelude, libraries, trust)
        }
        store.refresh()
        XCTAssertEqual(resolver.resolve(id: ids[0], bundled: page).1, .userPreludeFallback(componentsFile, LoomUserPrelude.changedReason))
        gate.signal()
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(ids.filter { resolver.resolve(id: $0, bundled: page).1 != .userPrelude(componentsFile) }, [])
    }

    func testAScreenCompilesAgainOnceItsSourcesComeBack() throws {
        let (store, resolver) = try installed()
        served["settings.main"] = "update-1"
        sources["settings.main"] = "state on = false\nText(pageInset * 2)"
        let bundled = try bundled("settings.main")
        unavailable = true
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.changedReason))
        XCTAssertTrue(store.waitUntilIdle())
        unavailable = false
        _ = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertTrue(store.waitUntilIdle())
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertEqual(origin, .userPrelude(componentsFile))
        XCTAssertEqual(text(document), "80")
    }
}

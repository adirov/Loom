import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class UserPreludeHostTests: XCTestCase {
    let key = Data((0..<32).map { UInt8(truncatingIfNeeded: $0 &* 11 &+ 5) })
    let prelude = """
    let pageInset = 20
    let rowInset = 14
    component Inset() { VStack(spacing: 0) { content }.padding(h: pageInset) }
    """
    var sources: [String: String] = [:]
    var directory: URL!
    var cacheDirectory: URL!
    let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)

    override func setUp() {
        super.setUp()
        sources = [
            "settings.main": "state on = false\nText(pageInset)",
            "settings.rows": "state query = \"\"\nInset { Text(rowInset) }",
            "settings.locked": "Text(pageInset)",
            "pay.sheet": "meta sensitive = true\nText(pageInset)",
            "player": "import host\nstate on = false\nText(pageInset).onTap { host.logout() }",
        ]
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("loom-user-prelude-\(UUID().uuidString)")
        directory = root.appendingPathComponent("overrides")
        cacheDirectory = root.appendingPathComponent("cache")
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        LoomCompilation.useInProcessCompiler()
        LoomScreenResolver.lockedScreen = { $0 == "settings.locked" }
    }

    override func tearDown() {
        LoomOverrideWatcher.shared(directory).stop()
        (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers
        LoomScreenResolver.lockedScreen = nil
        try? FileManager.default.removeItem(at: directory.deletingLastPathComponent())
        super.tearDown()
    }

    func resolver(_ store: LoomUserPrelude? = nil) -> LoomScreenResolver {
        var resolver = LoomScreenResolver(directory: directory, prelude: self.prelude, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        resolver.libraries = OverrideAccessTests.libraries()
        resolver.grantsAppAccess = true
        resolver.userPrelude = store
        return resolver
    }

    func bundled(_ id: String) throws -> Document {
        try LoomCompiler.compile(sources[id] ?? "Text(\"missing\")", prelude: prelude, libraries: OverrideAccessTests.libraries(), trust: .app)
    }

    func install(_ store: LoomUserPrelude) -> LoomScreenResolver {
        let resolver = resolver(store), folder = cacheDirectory
        let screens = sources.keys.sorted().map { id in
            LoomUserPrelude.Screen(id: id, servedKey: "", source: { [weak self] in self?.sources[id].map { Data($0.utf8) } })
        }
        store.install(resolver: resolver, abi: "abi-1", cacheDirectory: folder, servedKey: { _ in "" }, screens: { $0(screens) })
        XCTAssertTrue(store.waitUntilIdle())
        return resolver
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

    func testPurgingTheCachesDropsRetainedDocuments() throws {
        try writeComponents("let pageInset = 40")
        let store = LoomUserPrelude()
        let resolver = install(store)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "40")
        XCTAssertEqual(store.retainedDocuments.count, 1)
        LoomCaches.purge()
        XCTAssertEqual(store.retainedDocuments.count, 0)
        XCTAssertEqual(store.retainedDocuments.cost, 0)
    }

    func testOpenScreensFollowTheComponentsFileThroughTheWatcher() throws {
        let watcher = LoomOverrideWatcher.shared(directory)
        watcher.coalescing = 10
        let resolver = install(watcher.userPrelude)
        watcher.start { resolver.warm(id: $0) }
        _ = watcher.scans
        let bundled = try bundled("settings.main")
        let lock = NSLock()
        var origins: [LoomScreenOrigin] = []
        let subscription = watcher.subscribe(id: "settings.main") {
            let origin = resolver.resolve(id: "settings.main", bundled: bundled).1
            lock.lock()
            origins.append(origin)
            lock.unlock()
        }
        let components = directory.appendingPathComponent("components.loom")
        func settle() -> [LoomScreenOrigin] {
            watcher.flush()
            XCTAssertTrue(watcher.userPrelude.waitUntilIdle())
            watcher.flush()
            lock.lock()
            defer { lock.unlock() }
            return origins
        }
        try writeComponents("let pageInset = 40")
        let afterWrite = settle()
        XCTAssertEqual(afterWrite.first, .userPreludeFallback(components, LoomUserPrelude.waitingReason), "the screen shows its served document until it is warm")
        XCTAssertEqual(afterWrite.last, .userPrelude(components), "then it reloads with the recompiled document")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
        XCTAssertEqual(watcher.userPrelude.retainedScreens, 5, "three compiled screens and two ineligible ones")

        try FileManager.default.removeItem(at: components)
        try? FileManager.default.removeItem(at: LoomScreenResolver.signatureURL(components))
        let afterRemove = settle()
        XCTAssertEqual(afterRemove.last, .bundled, "removing the file brings the served screen back")
        XCTAssertFalse(watcher.userPrelude.isActive)
        XCTAssertEqual(watcher.userPrelude.retainedScreens, 0, "removing the file drops the whole index")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).0, bundled)
        withExtendedLifetime(subscription) {}
    }

    func testAgentToolsWriteDryRunAndRevertTheComponents() throws {
        let renders = directory.deletingLastPathComponent().appendingPathComponent("renders")
        let host = LoomDirectoryHost(bundled: { [:] }, overrides: directory, renderDirectory: renders, prelude: prelude, context: { LoomUIContext(theme: .light, localize: { $0 }) }, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true, grantsAppAccess: true)
        let tools = LoomAgentTools(host: host)
        let read = tools.call("loom_read_components", [:])
        XCTAssertEqual(read["constants"] as? [[String: String]], [["name": "pageInset", "value": "20"], ["name": "rowInset", "value": "14"]])
        let dry = tools.call("loom_write_components", ["source": "let pageInset = 24", "dry_run": true])
        XCTAssertEqual(dry["written"] as? Bool, false)
        XCTAssertEqual(dry["constants"] as? [String], ["pageInset"])
        XCTAssertTrue((dry["diff"] as? String)?.contains("+let pageInset = 24") == true, "\(dry)")
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.appendingPathComponent("components.loom").path))
        XCTAssertEqual(tools.call("loom_write_components", ["source": "let pageInset = 24"])["ok"] as? Bool, true)
        XCTAssertEqual(host.resolver.signature(of: directory.appendingPathComponent("components.loom")), .signed)
        XCTAssertEqual(tools.call("loom_read_components", [:])["constants"] as? [[String: String]], [["name": "pageInset", "value": "20", "user": "24"], ["name": "rowInset", "value": "14"]])
        XCTAssertEqual(tools.call("loom_write_components", ["source": "let pageInset = "])["ok"] as? Bool, false)
        let reverted = tools.call("loom_revert_components", [:])
        XCTAssertEqual(reverted["version"] as? Int, 0, "\(reverted)")
        XCTAssertEqual(reverted["canRedo"] as? Bool, true, "\(reverted)")
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.appendingPathComponent("components.loom").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.appendingPathComponent("components.loom.sig").path))
        XCTAssertEqual(tools.call("loom_redo", ["id": "components"])["version"] as? Int, 1)
        XCTAssertEqual(host.components(), "let pageInset = 24")
    }
}

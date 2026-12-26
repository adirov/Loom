#if canImport(QuartzCore)
import QuartzCore
#endif
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

extension UserPreludeTests {
    func skin(inset: Int, file: String) -> LoomScreenResolver.Skin {
        LoomScreenResolver.Skin(prelude: prelude.replacingOccurrences(of: "pageInset = 20", with: "pageInset = \(inset)"),
                                source: directory.appendingPathComponent("Skins/\(file).tgskin"),
                                isLocked: { _ in false }, replacement: { _ in nil }, failed: { _ in false })
    }

    func testSwitchRetriesOnlyTransientCompilerFailures() {
        let compile = LoomCompilation.compile
        func check(transient: Bool, recovers: Bool = false, chosen: Bool, attempts: Int) {
            let store = LoomUserPrelude()
            store.subscribedIDs = { ["settings.main"] }
            _ = install(store, cache: false)
            LoomCompilation.compile = { source, prelude, libraries, trust in
                guard recovers && store.compiles > 0 else {
                    throw LoomCompilation.Failure(message: "compiler failure", transient: transient)
                }
                return try compile(source, prelude, libraries, trust)
            }
            let ready = expectation(description: "switch")
            store.prepareSwitch(skin(inset: 31, file: "next"), cancelled: { false }) { success in
                XCTAssertEqual(success, chosen)
                ready.fulfill()
            }
            wait(for: [ready], timeout: 30)
            XCTAssertEqual(store.compiles, attempts)
        }
        check(transient: true, recovers: true, chosen: true, attempts: 2)
        check(transient: true, chosen: false, attempts: LoomUserPrelude.maxRetries + 1)
        check(transient: false, chosen: true, attempts: 1)
    }

    func testSwitchStagesLateSubscribersBeyondTheRetentionBudget() throws {
        var active: LoomScreenResolver.Skin?
        LoomScreenResolver.activeSkin = { active }
        defer { LoomScreenResolver.activeSkin = nil }
        let store = LoomUserPrelude()
        store.retainedCount = 0
        var open: Set<String> = ["settings.main"]
        store.subscribedIDs = { open }
        let resolver = install(store)
        let main = try bundled("settings.main"), rows = try bundled("settings.rows")
        let next = skin(inset: 31, file: "alternate")
        let ready = expectation(description: "swap")
        let ticket = Progress(totalUnitCount: 1)
        store.prepareSwitch(next, cancelled: { ticket.isCancelled }) { _ in XCTFail("cancelled switch") }
        ticket.cancel()
        store.prepareSwitch(next, cancelled: { false }) { success in
            XCTAssertTrue(success)
            let before = store.counters.decodes
            XCTAssertNil(active)
            var revealed = false
            LoomAppearance.change {
                #if !LOOM_PORTABLE
                XCTAssertTrue(CATransaction.disableActions())
                #endif
                active = next
                store.componentsChanged()
                LoomAppearance.afterChange { revealed = true }
                XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main).1, .userPrelude(next.source))
                XCTAssertEqual(resolver.resolve(id: "settings.rows", bundled: rows).1, .userPrelude(next.source))
                XCTAssertFalse(revealed)
            }
            XCTAssertTrue(revealed)
            XCTAssertFalse(LoomAppearance.isChanging)
            XCTAssertEqual(store.counters.decodes, before)
            ready.fulfill()
        }
        open.insert("settings.rows")
        wait(for: [ready], timeout: 30)
        XCTAssertTrue(store.waitUntilIdle())
    }

    func testRevertingToTheLastSkinIsSkinnedOnTheFirstResolve() throws {
        var active: LoomScreenResolver.Skin? = skin(inset: 23, file: "first")
        let first = active
        LoomScreenResolver.activeSkin = { active }
        defer { LoomScreenResolver.activeSkin = nil }
        let (store, resolver) = try installed(components: nil)
        let main = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: main).0), "23")

        active = nil
        settle(store) { $0.componentsChanged() }
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main).1, .bundled)
        let compiled = store.compiles

        active = first
        store.componentsChanged()
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: main)
        XCTAssertEqual(origin, .userPrelude(first!.source), "the previous skin's copies come back before any warm-up")
        XCTAssertEqual(text(document), "23")
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(store.compiles, compiled, "nothing compiles again")
    }

    func testPreparedSkinIsSkinnedOnTheFirstResolveAfterItActivates() throws {
        let current = skin(inset: 23, file: "first")
        let next = skin(inset: 31, file: "second")
        var active: LoomScreenResolver.Skin? = current
        LoomScreenResolver.activeSkin = { active }
        defer { LoomScreenResolver.activeSkin = nil }
        let store = LoomUserPrelude()
        store.subscribedIDs = { ["settings.main"] }
        let resolver = install(store)
        let main = try bundled("settings.main")
        func prepare() {
            XCTAssertFalse(store.isPrepared(next))
            let ready = expectation(description: "prepared")
            store.prepare(next, within: 30) { ready.fulfill() }
            wait(for: [ready], timeout: 30)
            XCTAssertTrue(store.waitUntilIdle())
            XCTAssertTrue(store.isPrepared(next))
        }
        prepare()
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: main).0), "23", "preparing never changes what the current skin shows")

        store.subscribedIDs = { ["settings.main", "settings.rows"] }
        let compiled = store.compiles
        prepare()
        XCTAssertEqual(store.compiles, compiled + 1, "only the newly opened screen compiles")

        active = next
        store.componentsChanged()
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: main)
        XCTAssertEqual(origin, .userPrelude(next.source))
        XCTAssertEqual(text(document), "31")
        XCTAssertEqual(resolver.resolve(id: "settings.rows", bundled: try bundled("settings.rows")).1, .userPrelude(next.source))
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: try bundled("settings.rows")).0), "14")
    }

    func testStashedSkinsAreBounded() throws {
        var active: LoomScreenResolver.Skin?
        LoomScreenResolver.activeSkin = { active }
        defer { LoomScreenResolver.activeSkin = nil }
        let store = LoomUserPrelude()
        store.stashedCount = 2
        _ = install(store)
        for inset in 21...25 {
            active = skin(inset: inset, file: "s\(inset)")
            settle(store) { $0.componentsChanged() }
        }
        XCTAssertEqual(store.stashedKeys.count, 2)
    }

    func testADebugRelaunchAfterARebuildShowsTheLastCopiesUntilTheWarmUpReplacesThem() throws {
        activateSkin(inset: 23)
        defer { LoomScreenResolver.activeSkin = nil }
        _ = install(LoomUserPrelude())
        let main = try bundled("settings.main")

        let store = LoomUserPrelude()
        store.restoresStaleLaunchIndex = true
        let resolver = self.resolver(store)
        let folder: URL? = cacheDirectory
        store.install(resolver: resolver, abi: "abi-2", cacheDirectory: folder, servedKey: { [weak self] in self?.served[$0] ?? "" },
                      screens: { [weak self] completion in completion(self?.screens()) }, warm: false)
        XCTAssertTrue(store.isPrimed)
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main).1, .userPrelude(skinFile), "the first frame takes the last build's copy")
        settle(store) { $0.refresh() }
        XCTAssertGreaterThan(store.compiles, 0, "the warm-up compiles again for the new build")
        let (document, origin) = resolver.resolve(id: "settings.main", bundled: main)
        XCTAssertEqual(origin, .userPrelude(skinFile))
        XCTAssertEqual(text(document), "23")
        XCTAssertTrue(relaunch(abi: "abi-2").0.isPrimed, "the new build's index replaced the old one")
    }

    func testOnlyOfficialSkinsKeepBundledSensitiveActionsOnProtectedAndLockedScreens() throws {
        let styled = prelude.replacingOccurrences(of: "pageInset = 20", with: "pageInset = 27")
        func skin(_ file: String, official: Bool) -> LoomScreenResolver.Skin {
            LoomScreenResolver.Skin(prelude: styled, protectedPrelude: styled, source: directory.appendingPathComponent(file),
                                    isLocked: { _ in false }, isProtected: { $0 == "player" },
                                    replacement: { _ in nil }, failed: { _ in false }, official: official)
        }
        let active = skin("Skins/desk.tgskin", official: true)
        LoomScreenResolver.activeSkin = { active }
        defer { LoomScreenResolver.activeSkin = nil }
        for id in ["settings.locked", "settings.main"] { sources[id] = sources["player"] }
        servedSources = sources
        let (store, resolver) = try installed(components: nil)
        let player = try bundled("player")
        for id in ["player", "settings.locked", "settings.main"] {
            let (document, origin) = resolver.resolve(id: id, bundled: player)
            XCTAssertEqual(origin, .userPrelude(active.source))
            XCTAssertEqual(text(document), "27")
            XCTAssertTrue(origin.isOfficialSkin)
            #if DEBUG
            XCTAssertEqual(resolver.skinStatus(id: id, document: document, origin: origin)["status"], "applied")
            #endif
        }
        let sensitive = try bundled("pay.sheet")
        XCTAssertEqual(resolver.resolve(id: "pay.sheet", bundled: sensitive).1, .bundled)
        XCTAssertFalse(LoomScreenOrigin.override(active.source).isOfficialSkin)
        #if DEBUG
        XCTAssertEqual(resolver.skinStatus(id: "pay.sheet", document: sensitive, origin: .bundled)["status"], "refusal")
        XCTAssertEqual(resolver.skinStatus(id: "player", document: player, origin: .userPreludeFallback(active.source, LoomUserPrelude.waitingReason))["status"], "not warmed")
        #endif
        let plain = try resolver.compile("state on = false\nText(pageInset)")
        let rejected = resolver.resolve(id: "player", bundled: plain).1
        guard case .userPreludeFallback = rejected else { return XCTFail("new sensitive call") }
        #if DEBUG
        XCTAssertEqual(resolver.skinStatus(id: "player", document: plain, origin: rejected)["status"], "fallback")
        #endif

        let imported = skin("Skins/mine.tgskin", official: false)
        LoomScreenResolver.activeSkin = { imported }
        settle(store) { $0.componentsChanged() }
        let failure = resolver.resolve(id: "player", bundled: player).1
        guard case .userPreludeFallback = failure else { return XCTFail("an imported skin never keeps it") }
        XCTAssertFalse(LoomScreenOrigin.userPrelude(imported.source).isOfficialSkin)
        #if DEBUG
        XCTAssertEqual(resolver.skinStatus(id: "player", document: player, origin: failure)["status"], "failure")
        #endif
    }
}

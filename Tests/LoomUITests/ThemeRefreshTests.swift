import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ThemeRefreshTests: LoomUITestCase {
    private final class Probe {
        var pending: [LoomCall] = []
        var subscriptions = 0
        var cancels = 0
        var push: ((Value) -> Void)?
    }

    private func libraries(_ probe: Probe) -> LoomLibraries {
        let l = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
            LoomFunction("ask", kind: .action, access: .app, summary: "Keeps the call to reply later."),
            LoomFunction("feed", kind: .source, access: .app, summary: "Counts subscriptions."),
        ])])
        l.implementAction("probe.ask") { [weak probe] _, call in probe?.pending.append(call) }
        l.implementSource("probe.feed") { [weak probe] _, _, push in
            probe?.subscriptions += 1
            probe?.push = push
            return { [weak probe] in probe?.cancels += 1 }
        }
        return l
    }

    private let source = """
    import probe
    state converting = false
    state feed = 0 from probe.feed()
    state typed = ""
    on ask() { converting = true; probe.ask() }
    on done(ok) { converting = false; typed = ok }
    VStack(spacing: 0) {
        Text(l10n("Title"))
        Text(converting ? "converting" : "idle").id("status")
        Text("feed \\(feed)")
        ScrollView { VStack(spacing: 0) { for i in range(60) { Text("Row \\(i)").frame(height: 30) } } }.frame(height: 200)
    }
    """

    private func context(_ theme: LoomTheme, _ libraries: LoomLibraries, title: String = "Title") -> LoomUIContext {
        var c = LoomUIContext(theme: theme, localize: { $0 == "Title" ? title : $0 })
        c.libraries = libraries
        return c
    }

    private func makeView(_ probe: Probe, theme: LoomTheme = .light) throws -> LoomView {
        let doc = try Document(data: LoomCompiler.compile(source, libraries: libraries(probe), trust: .app).encoded())
        let view = LoomView(document: doc, context: context(theme, libraries(probe)), frame: NSRect(x: 0, y: 0, width: 300, height: 320))
        view.trust = .app
        return shown(view)
    }

    func testAReplyAfterAThemeSwitchReachesTheScreen() throws {
        let probe = Probe()
        let view = try makeView(probe)
        view.handle("ask")
        XCTAssertEqual(texts(view)[1], "converting")
        XCTAssertEqual(probe.pending.count, 1)
        let runtime = view.runtime
        view.update(context: context(.dark, libraries(probe)))
        XCTAssertTrue(view.runtime === runtime, "a theme switch keeps the runtime")
        probe.pending[0].send("done", [.string("ok")])
        awaitMain()
        view.updateNow()
        XCTAssertEqual(texts(view)[1], "idle", "the reply sent after the switch is handled")
        XCTAssertEqual(view.runtime.value(of: "typed"), .string("ok"))
    }

    func testSourcesKeepRunningAndStateSurvives() throws {
        let probe = Probe()
        let view = try makeView(probe)
        probe.push?(.int(3))
        awaitMain()
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 240)
        view.update(context: context(.dark, libraries(probe)))
        view.update(context: context(.light, libraries(probe)))
        XCTAssertEqual(probe.subscriptions, 1, "sources are not restarted")
        XCTAssertEqual(probe.cancels, 0, "sources are not cancelled")
        XCTAssertEqual(texts(view)[2], "feed 3")
        XCTAssertEqual(scroll.scrollOffset.y, 240, "the scroll position survives")
        probe.push?(.int(4))
        awaitMain()
        view.updateNow()
        XCTAssertEqual(texts(view)[2], "feed 4", "the original subscription still feeds the screen")
    }

    func testLanguageChangeReevaluatesText() throws {
        let probe = Probe()
        let view = try makeView(probe)
        XCTAssertEqual(texts(view).first, "Title")
        view.update(context: context(.light, libraries(probe), title: "Заголовок"))
        XCTAssertEqual(texts(view).first, "Заголовок")
        XCTAssertEqual(probe.subscriptions, 1)
    }

    func testNewCapabilitiesAreAdoptedWithoutAThemeChange() throws {
        let probe = Probe()
        let doc = try Document(data: LoomCompiler.compile(source, libraries: libraries(probe), trust: .app).encoded())
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 320))
        view.trust = .app
        view.updateNow()
        XCTAssertEqual(probe.subscriptions, 0)
        view.update(context: context(.light, libraries(probe)))
        XCTAssertEqual(probe.subscriptions, 1, "libraries that resolve new functions are installed")
        view.update(context: context(.light, libraries(probe)))
        XCTAssertEqual(probe.subscriptions, 1, "equivalent libraries keep the running sources")
    }

    private func snapshot(_ view: LoomView) -> Data {
        view.updateNow()
        CATransaction.flush()
        return try! picture(of: view.layer!, view.bounds)
    }

    func testSwitchedScreenLooksLikeAFreshOpenInTheNewTheme() throws {
        let probe = Probe()
        let switched = try makeView(probe, theme: .light)
        switched.update(context: context(.dark, libraries(probe)))
        let freshProbe = Probe()
        let fresh = try makeView(freshProbe, theme: .dark)
        XCTAssertEqual(snapshot(switched), snapshot(fresh))
        let lightProbe = Probe()
        XCTAssertNotEqual(snapshot(switched), snapshot(try makeView(lightProbe, theme: .light)))
        withExtendedLifetime((freshProbe, lightProbe)) {}
    }

    func testViewAndProbeAreFreedAfterSwitches() throws {
        weak var weakView: LoomView?
        weak var weakRuntime: LoomListPublisher?
        let probe = Probe()
        try autoreleasepool {
            let view = try makeView(probe)
            view.handle("ask")
            view.update(context: context(.dark, libraries(probe)))
            weakView = view
            weakRuntime = view.runtime
            windows.forEach { $0.contentView = nil; $0.close() }
            windows = []
        }
        probe.pending = []
        let deadline = Date().addingTimeInterval(5)
        while (weakView != nil || weakRuntime != nil) && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView, "LoomView leaked after a theme switch")
        XCTAssertNil(weakRuntime, "runtime leaked after a theme switch")
        XCTAssertEqual(probe.cancels, 1, "the source ends with the view")
    }
    func testInstalledLibrariesReplaceEvenTheSameFunctions() throws {
        let first = Probe(), second = Probe()
        let view = try makeView(first)
        XCTAssertEqual(first.subscriptions, 1)
        view.install(libraries: libraries(second))
        XCTAssertEqual(first.cancels, 1, "an explicit install replaces the running implementation")
        XCTAssertEqual(second.subscriptions, 1)
        view.handle("ask")
        XCTAssertEqual(second.pending.count, 1)
        XCTAssertEqual(first.pending.count, 0)
    }

    func testNativeControlsAreRebuiltInTheNewThemeAcrossASwitch() throws {
        let probe = Probe()
        var made: [ThemeRecordingControl] = []
        func ctx(_ theme: LoomTheme) -> LoomUIContext {
            var c = context(theme, libraries(probe))
            c.nativeControls = [.toggle]
            c.makeNativeControl = { _, _ in let f = ThemeRecordingControl(); made.append(f); return f }
            return c
        }
        let doc = try Document(data: LoomCompiler.compile("state on = true\nVStack { Toggle(isOn: $on) }").encoded())
        let view = LoomView(document: doc, context: ctx(.light), frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        shown(view)
        XCTAssertEqual(made.count, 1)
        view.update(context: ctx(.dark))
        XCTAssertEqual(made.count, 2, "native views are made again for the new theme, like a fresh open")
        XCTAssertNil(made.first?.view.superview, "the old control is removed")
        XCTAssertTrue(made.last?.view.superview === view)
        XCTAssertEqual(made.last?.themes.last, true)
        XCTAssertEqual(view.subviews.filter { v in made.contains { $0.view === v } }.count, 1, "never duplicated")
    }
}

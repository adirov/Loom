import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class LoomViewSharedTests: XCTestCase {
    private final class UnusedPlugin: LoomViewPlugin {
        func didRender(_ view: LoomView) {}
        func detach(_ view: LoomView) {}
    }

    private func makeView(_ source: String, frame: CGRect = CGRect(x: 0, y: 0, width: 200, height: 120), trust: LoomTrust = .app, theme: LoomTheme = .light) throws -> LoomView {
        let document = try LoomCompiler.compile(source)
        let view = LoomView(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), frame: frame, trust: trust)
        view.updateNow()
        return view
    }

    func testPresentationUpdateBatchesThemeAndStateRender() throws {
        let view = try makeView("""
        state count = 0
        on inc { count = count + 1 }
        Rect().fill("background").id("box")
        """)
        let before = view.renderPasses
        var seenDarkInside = false
        var passesInside = -1
        view.performPresentationUpdate {
            view.theme = .dark
            seenDarkInside = view.theme.isDark
            XCTAssertTrue(view.handle("inc"))
            passesInside = view.renderPasses
        }
        XCTAssertTrue(seenDarkInside)
        XCTAssertEqual(passesInside, before)
        XCTAssertTrue(view.theme.isDark)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
        XCTAssertEqual(view.renderPasses, before + 1)
    }

    func testADragHeldPastAnEdgeScrollsUntilItsEnd() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 120)), view = try makeView("ScrollView { Rect().frame(width: 200, height: 4000) }.fillWidth().fillHeight().id(\"list\")")
        window.root.addSubview(view)
        view.setScrollInsets(top: 30, bottom: 0)
        view.scrollerInsets = NSEdgeInsets(top: 0, left: 0, bottom: 40, right: 0)
        view.updateNow()
        let list = try XCTUnwrap(view.element(withId: "list"))
        func event(_ kind: LoomEventKind, _ y: CGFloat) -> InputEventStub { InputEventStub(kind, in: window, at: CGPoint(x: 100, y: y)) }
        func moved(_ change: () -> Void) -> CGFloat {
            let before = list.scrollOffset.y
            change()
            return list.scrollOffset.y - before
        }
        func rest() { RunLoop.main.run(until: Date().addingTimeInterval(0.2)) }
        view.scroll(list, by: 2000)
        for (y, step, next) in [(60, 0, 0), (20, -10, -10), (90, 10, 10), (-470, -500, -24), (580, 500, 24), (60, 0, 0)] as [(CGFloat, CGFloat, CGFloat)] {
            XCTAssertEqual(moved { view.autoscroll(list, with: event(.primaryDragged, y)) }, step, accuracy: 0.5, "\(y)")
            let held = moved(rest)
            XCTAssertTrue(next == 0 ? held == 0 : (1...5).contains((held / next).rounded()), "\(y) \(held)")
        }
        view.autoscroll(list, with: event(.primaryDragged, 90))
        _ = window.send(event(.primaryUp, 90))
        XCTAssertEqual(moved(rest), 0)
        view.autoscroll(list, with: event(.primaryDragged, 90))
        view.removeFromSuperview()
        XCTAssertEqual(moved(rest), 0)
    }

    func testTheLastThemeOfAPresentationUpdateWins() throws {
        let source = "Rect().fill(\"background\").id(\"box\")", light = LoomUIContext(theme: .light, localize: { $0 })
        let next = try LoomCompiler.compile("Rect().fill(\"accent\").id(\"next\")")
        for document in [nil, next] {
            let view = try makeView(source)
            view.performPresentationUpdate {
                view.theme = .dark
                view.update(context: light, document: document)
                XCTAssertFalse(view.theme.isDark)
            }
            XCTAssertFalse(view.theme.isDark)
            view.performPresentationUpdate {
                view.update(context: light, document: document)
                view.theme = .dark
            }
            XCTAssertTrue(view.theme.isDark)
        }
    }

    func testActionsPublishEmitAndLibraries() throws {
        let view = try makeView("""
        state count = 0
        on bump(n) {
            count = count + n
            emit("bumped", count)
        }
        Rect().id("box")
        """)
        var emitted: [(String, [Value])] = []
        view.onEmit = { emitted.append(($0, $1)) }
        let beforeActions = view.userActions
        XCTAssertTrue(view.handle("bump", [.int(3)], directInput: true))
        XCTAssertFalse(view.handle("missing"))
        XCTAssertEqual(view.userActions, beforeActions + 1)
        XCTAssertEqual(emitted.count, 1)
        XCTAssertEqual(emitted.first?.0, "bumped")
        XCTAssertEqual(emitted.first?.1, [.int(3)])
        view.publish("count", .int(9))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(9))
        view.install(libraries: LoomLibraries())
        view.startSources()
        view.cancelPendingAwaits()
    }

    func testUpdateRefreshesContextAndPreservesStateOnDocumentSwap() throws {
        let first = try LoomCompiler.compile("""
        state count = 1
        Rect().fill("background").id("first")
        """)
        let second = try LoomCompiler.compile("""
        state count = 0
        Rect().fill("background").id("second")
        """)
        let view = LoomView(document: first, context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 120, height: 80), trust: .app)
        view.updateNow()
        view.publish("count", .int(7))
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertTrue(view.theme.isDark)
        XCTAssertNotNil(view.element(withId: "first"))
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: second)
        view.updateNow()
        XCTAssertFalse(view.theme.isDark)
        XCTAssertNotNil(view.element(withId: "second"))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(7))
    }

    func testConfigureTableSetsAllSharedOptions() throws {
        let document = try LoomCompiler.compile("""
        meta structuralAnimation = 0.25
        meta background = "surface"
        meta acceptsFocus = false
        meta table = [
            "suppressRowMotion": true,
            "margin": 42,
            "padViewport": true,
            "keep": 7
        ]
        Rect().id("box")
        """)
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 120, height: 80), trust: .app)
        view.configureTable(from: document)
        XCTAssertEqual(view.structuralAnimation, 0.25, accuracy: 0.0001)
        XCTAssertEqual(view.backgroundToken, "surface")
        XCTAssertFalse(view.acceptsFocus)
        XCTAssertTrue(view.suppressesRowMotion)
        XCTAssertEqual(view.lazyMargin, 42, accuracy: 0.0001)
        XCTAssertEqual(view.lazyViewportPadding, 0.25, accuracy: 0.0001)
        XCTAssertEqual(view.lazyKeep, 7, accuracy: 0.0001)
    }

    func testPlaybackInsetsScrollAndQueries() throws {
        let view = try makeView("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 200, height: 80).id("tap").onTap { }
                Rect().frame(width: 200, height: 300).id("plain")
            }
        }.frame(width: 200, height: 100).id("list")
        """)
        view.setPlaybackActive(false)
        XCTAssertFalse(view.playbackActive)
        view.setPlaybackActive(true)
        XCTAssertTrue(view.playbackActive)

        view.setScrollInsets(top: 12, bottom: 20)
        let scroll = try XCTUnwrap(view.element(withId: "list"))
        XCTAssertEqual(scroll.contentInsetTop, 12, accuracy: 0.001)
        XCTAssertEqual(scroll.contentInsetBottom, 20, accuracy: 0.001)
        XCTAssertEqual(view.overscroll(of: scroll), 0, accuracy: 0.001)
        XCTAssertTrue(view.scroll(id: "list", toOffset: 40, animated: false))
        XCTAssertFalse(view.scroll(id: "missing", toOffset: 10, animated: false))
        XCTAssertEqual(scroll.scrollOffset.y, 40, accuracy: 0.5)
        view.scroll(scroll, by: 15)
        XCTAssertEqual(scroll.scrollOffset.y, 55, accuracy: 0.5)

        let tappable = try XCTUnwrap(view.element(withId: "tap"))
        let plain = try XCTUnwrap(view.element(withId: "plain"))
        XCTAssertTrue(view.isInteractive(tappable))
        XCTAssertFalse(view.isInteractive(plain))
        XCTAssertIdentical(view.secretField("pin"), view.secretField("pin"))
        XCTAssertNil(view.plugin(UnusedPlugin.self))
        view.setInteractionHidden(true, id: "tap")
        XCTAssertNotNil(view.interactionView(id: "tap"))
        view.setInteractionHidden(false, id: "tap")

        view.setGradientSpace("chat", offset: 0) { _ in LoomTheme.light.color(nil, default: "accent") }
        view.setGradientSpaceOffset("chat", 24)
        view.removeGradientSpace("chat")
        view.forgetKeyframeMirrors()

        var insideAppearance = false
        LoomView.replaceAppearance { insideAppearance = LoomView.isReplacingAppearance }
        XCTAssertTrue(insideAppearance)
        XCTAssertFalse(LoomView.isReplacingAppearance)
    }

    func testBindLazyRowResourcesRespectsTrust() throws {
        let source = """
        state items = [1, 2, 3]
        ScrollView {
            List(spacing: 0) {
                for item in items key item {
                    Rect().frame(width: 100, height: 20)
                }
            }
        }.frame(width: 100, height: 60)
        """
        let document = try LoomCompiler.compile(source)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let frame = CGRect(x: 0, y: 0, width: 100, height: 60)
        let untrusted = LoomView(document: document, context: context, frame: frame, trust: .untrusted, rendersInitially: false)
        let untrustedList = try XCTUnwrap(untrusted.runtime.lazyForEaches.first)
        XCTAssertFalse(untrusted.bindLazyRowResources(to: untrustedList, prepare: { _, _ in }, retire: { _ in }))

        let appView = LoomView(document: document, context: context, frame: frame, trust: .app, rendersInitially: false)
        let appList = try XCTUnwrap(appView.runtime.lazyForEaches.first)
        XCTAssertTrue(appView.bindLazyRowResources(to: appList, prepare: { _, _ in }, retire: { _ in }))
    }
}

#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableMenuTests: HeldMotionTestCase {
    private static let source = """
    state items = []
    state selected = -1
    state hovered = -1
    state scrolls = false
    VStack(spacing: 0) { for item, i in items { Rect().frame(width: 160, height: 28).onTap { emit("menuPick", i) }.id("menu.\\(i)") } }.frame(width: 160)
    """
    private var window = LoomViewWindow(size: CGSize(width: 600, height: 400))
    private let owner = LoomHostView(frame: CGRect(x: 20, y: 20, width: 100, height: 40))
    private var picked: [[Int]] = [], closed = 0, held: [LoomMenuPresenter] = []

    override func setUp() {
        super.setUp()
        window.root.addSubview(owner)
    }

    override func tearDown() {
        LoomMenuPanel.motion = nil
        LoomMenuPresenter.closeAll()
        super.tearDown()
    }

    private func open(_ entries: [LoomMenuEntry], at point: CGPoint = CGPoint(x: 40, y: 50), _ backdrop: LoomMenuPanel.Backdrop = .veil, by mode: LoomMenuPresenter.AppearMode = .click,
                      under top: LoomHostView? = nil, of source: String = PortableMenuTests.source, width: Int = 160, _ prepare: (LoomMenuPresenter) -> Void = { _ in }) throws -> LoomMenuPresenter {
        let document = try LoomCompiler.compile(source.replacingOccurrences(of: "160", with: "\(width)"))
        let menu = LoomMenuPresenter(entries: entries, style: .init(backdrop: backdrop, dark: false, fill: .white), appearMode: mode) { items in
            LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["items": items], trust: .app, rendersInitially: false)
        }
        menu.onPick = { [weak self] in self?.picked.append($0) }
        menu.onClose = { [weak self] in self?.closed += 1 }
        menu.topPanel = top.map { LoomMenuPresenter.TopPanel(view: $0) }
        prepare(menu)
        _ = window.send(HostEvent(.moved, in: window, at: point))
        menu.show(event: HostEvent(.secondaryDown, in: window, at: point), from: owner)
        held.append(menu)
        return menu
    }

    private func key(_ code: UInt16) -> Bool { window.send(HostEvent(.keyDown, in: window, key: code)) }
    private func shown(_ menu: LoomMenuPresenter, _ level: Int = 0) -> CGRect { menu.levels[level].surface.panel.convert(menu.levels[level].surface.panel.bounds, to: nil) }
    private var three: [LoomMenuEntry] { ["Reply", "Copy", "Delete"].map { LoomMenuEntry(title: $0) } }

    func testTheMenuOpensUnderThePointerInsideTheWindow() throws {
        let menu = try open(three)
        let rect = shown(menu)
        XCTAssertEqual(rect.size, CGSize(width: max(160, LoomMenuLayout.minWidth), height: 84))
        XCTAssertEqual(rect.minY, 50, accuracy: 0.5)
        XCTAssertEqual(rect.minX, 42, accuracy: 0.5)
        let low = try open(three, at: CGPoint(x: 590, y: 395))
        XCTAssertTrue(window.root.bounds.contains(shown(low)), "\(shown(low))")
    }

    func testArrowsAndReturnPickARow() throws {
        let menu = try open(three)
        XCTAssertTrue(key(125))
        XCTAssertTrue(key(125))
        XCTAssertEqual(menu.levels[0].selected, 1)
        XCTAssertEqual(menu.levels[0].content.runtime.value(of: "selected"), .int(1))
        XCTAssertTrue(key(36))
        XCTAssertEqual(picked, [[1]])
        XCTAssertEqual(closed, 1)
        XCTAssertFalse(key(125), "a closed menu takes no keys")
    }

    func testUnderATitleBarAMenuOpensAndHearsThePointerWhereItIs() throws {
        window.root.frame.origin.y = 30
        let menu = try open(three, at: CGPoint(x: 40, y: 80)), panel = menu.levels[0].surface.panel
        XCTAssertEqual(panel.convert(CGPoint.zero, to: window.root).y, 50, accuracy: 0.5)
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: 100, y: 80 + 14)))
        XCTAssertEqual(menu.levels[0].hovered, 0)
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: 100, y: 80 + 70)))
        XCTAssertEqual(menu.levels[0].hovered, 2)
    }

    func testTheSelectionFollowsItsRowThroughAnUpdate() throws {
        let source = NSObject()
        func rows(_ ids: String...) -> [LoomMenuEntry] {
            ids.map {
                var row = LoomMenuEntry(title: $0)
                row.id = .string($0)
                return row
            }
        }
        let menu = try open(rows("a", "b")) { $0.rootSource = source; $0.firstRow = 1 }
        XCTAssertEqual(menu.levels[0].selected, 1)
        menu.update(source: source, entries: rows("new", "a", "b"))
        XCTAssertEqual(menu.levels[0].selected, 2)
        XCTAssertEqual(menu.levels[0].content.runtime.value(of: "selected"), .int(2))
        menu.update(source: source, entries: rows("new", "a"))
        XCTAssertNil(menu.levels[0].selected)
    }

    func testAMenuThatStaysAtItsTriggerIsOnlyPushedInsideTheWindow() throws {
        let menu = try open(three, at: CGPoint(x: 590, y: 395)) { $0.staysAtTrigger = true }
        XCTAssertEqual(shown(menu).maxX, 600 - LoomMenuPlacement.margin, accuracy: 0.5)
        XCTAssertEqual(shown(menu).maxY, 400 - LoomMenuPlacement.margin, accuracy: 0.5)
    }

    func testALongMenuUsesTheHeightOfTheWindow() throws {
        let menu = try open((0 ..< 40).map { LoomMenuEntry(title: "\($0)") })
        XCTAssertEqual(shown(menu).height, 400 - 2 * LoomMenuPlacement.inset, accuracy: 0.5)
    }

    func testEscapeAndAClickOutsideClose() throws {
        _ = try open(three)
        XCTAssertTrue(key(53))
        XCTAssertEqual(closed, 1)
        _ = try open(three)
        for kind in [LoomEventKind.primaryDown, .primaryUp] { _ = window.send(HostEvent(kind, in: window, at: CGPoint(x: 500, y: 300))) }
        XCTAssertEqual(closed, 2)
        XCTAssertTrue(picked.isEmpty)
    }

    func testThePointerHighlightsARowAndAClickPicksIt() throws {
        let menu = try open(three)
        let point = CGPoint(x: shown(menu).midX, y: shown(menu).minY + 70)
        _ = window.send(HostEvent(.moved, in: window, at: point))
        XCTAssertEqual(menu.levels[0].hovered, 2)
        XCTAssertFalse(window.send(HostEvent(.primaryDown, in: window, at: point)), "the row's document gets the press")
        XCTAssertFalse(menu.isClosed)
        menu.levels[0].content.click(at: menu.levels[0].content.convert(point, from: nil))
        XCTAssertEqual(picked, [[2]])
    }

    func testTheRowUnderThePointerIsNotTheChosenOne() throws {
        let menu = try open(three), row = CGPoint(x: shown(menu).midX, y: shown(menu).minY + 40)
        _ = window.send(HostEvent(.moved, in: window, at: row))
        XCTAssertEqual(menu.levels[0].content.runtime.value(of: "hovered"), .int(1))
        XCTAssertTrue(key(36))
        XCTAssertEqual([menu.levels[0].selected, menu.levels[0].hovered], [nil, 1])
        XCTAssertFalse(menu.isClosed)
        XCTAssertTrue(key(125))
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: 500, y: 300)))
        XCTAssertEqual([menu.levels[0].selected, menu.levels[0].hovered], [0, nil])
        XCTAssertEqual(menu.levels[0].content.runtime.value(of: "hovered"), .int(-1))
        XCTAssertTrue(key(36))
        XCTAssertEqual(picked, [[0]])
    }

    func testARowUnderAStillPointerOpensTheSubmenuItGets() throws {
        let menu = try open(three), source = NSObject(), entries = [LoomMenuEntry(title: "Reply"), LoomMenuEntry(title: "Copy", submenu: three), LoomMenuEntry(title: "Delete")]
        menu.levels[0].source = source
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: shown(menu).midX, y: shown(menu).minY + 40)))
        menu.update(source: source, entries: entries)
        XCTAssertEqual(menu.levels.count, 1)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        XCTAssertEqual(menu.levels.map(\.parentRow), [nil, 1])
        menu.update(source: source, entries: three)
        XCTAssertEqual(menu.levels.count, 1)
        XCTAssertNil(menu.levels[0].selected)
    }

    func testATimerThatFoundNoSubmenuDoesNotStopTheNextOne() throws {
        let source = NSObject(), entries = [LoomMenuEntry(title: "Reply"), LoomMenuEntry(title: "Copy", submenu: three), LoomMenuEntry(title: "Delete")], menu = try open(entries)
        menu.levels[0].source = source
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: shown(menu).midX, y: shown(menu).minY + 40)))
        for (rows, levels) in [(three, [nil]), (entries, [nil, 1])] {
            menu.update(source: source, entries: rows)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
            XCTAssertEqual(menu.levels.map(\.parentRow), levels)
        }
    }

    func testAnUpdateClosesASubmenuWhoseRowIsSwitchedOffOrThatHasNoRows() throws {
        let source = NSObject(), child = NSObject(), on = LoomMenuEntry(title: "Mute", submenu: three, source: child)
        let menu = try open([on]), off = LoomMenuEntry(title: "Mute", enabled: false, submenu: three, source: child)
        menu.levels[0].source = source
        for (updated, entries) in [(source, [off]), (child, [])] {
            menu.update(source: source, entries: [on])
            menu.presentSubmenu(from: menu.levels[0], row: 0)
            XCTAssertEqual(menu.levels.count, 2)
            menu.update(source: updated, entries: entries)
            XCTAssertEqual(menu.levels.count, 1)
            XCTAssertNil(menu.levels[0].selected)
        }
    }

    func testASubmenuOpensBesideItsRowAndClosesWithTheMenu() throws {
        let menu = try open([LoomMenuEntry(title: "Mute", submenu: three), LoomMenuEntry(title: "Pin")])
        menu.presentSubmenu(from: menu.levels[0], row: 0)
        XCTAssertEqual(menu.levels.count, 2)
        let parent = shown(menu), child = shown(menu, 1)
        XCTAssertGreaterThan(child.minX, parent.midX)
        XCTAssertEqual(child.minY, parent.minY, accuracy: 30)
        menu.activate(menu.levels[1], row: 2, byMouse: true)
        XCTAssertEqual(picked, [[0, 2]])
        XCTAssertTrue(menu.isClosed)
    }

    private func use(windowOf size: CGSize) {
        window = LoomViewWindow(size: size)
        window.root.addSubview(owner)
    }

    func testAMenuStaysInsideANarrowWindow() throws {
        use(windowOf: CGSize(width: 380, height: 500))
        for x in stride(from: CGFloat(5), through: 375, by: 10) {
            let menu = try open(three, at: CGPoint(x: x, y: 100), width: 240)
            XCTAssertTrue(window.root.bounds.contains(shown(menu)), "a press at \(x): \(shown(menu))")
            menu.close()
        }
    }

    func testASubmenuStaysInsideANarrowWindow() throws {
        use(windowOf: CGSize(width: 380, height: 500))
        for x in stride(from: CGFloat(5), through: 375, by: 10) {
            let menu = try open([LoomMenuEntry(title: "Mute", submenu: three), LoomMenuEntry(title: "Pin")], at: CGPoint(x: x, y: 100))
            menu.presentSubmenu(from: menu.levels[0], row: 0)
            XCTAssertEqual(menu.levels.count, 2)
            XCTAssertTrue(window.root.bounds.contains(shown(menu, 1)), "a press at \(x): \(shown(menu, 1))")
            menu.close()
        }
    }

    func testAResizedWindowClosesTheMenu() throws {
        let menu = try open(three, at: CGPoint(x: 500, y: 300))
        window.root.frame = CGRect(x: 0, y: 0, width: 380, height: 500)
        XCTAssertTrue(menu.isClosed)
        XCTAssertEqual(closed, 1)
    }

    private func check(_ view: LoomHostView, grewTo scale: CGFloat, from point: CGPoint, line: UInt = #line) {
        let rest = view.convert(view.bounds, to: nil), shown = view.shownFrame.offsetBy(dx: rest.minX - view.frame.minX, dy: rest.minY - view.frame.minY)
        let origin = CGPoint(x: min(max(point.x, rest.minX), rest.maxX), y: min(max(point.y, rest.minY), rest.maxY))
        let expected = [origin.x + (rest.minX - origin.x) * scale, origin.y + (rest.minY - origin.y) * scale, rest.width * scale, rest.height * scale]
        for (number, wanted) in zip([shown.minX, shown.minY, shown.width, shown.height], expected) { XCTAssertEqual(number, wanted, accuracy: 1e-4, "\(shown)", line: line) }
    }

    func testAMenuGrowsOutOfThePointerAsOnTheMac() throws {
        for (point, backdrop) in [(CGPoint(x: 40, y: 50), LoomMenuPanel.Backdrop.veil), (CGPoint(x: 300, y: 350), .blur), (CGPoint(x: 590, y: 395), .veil)] {
            let panel = try open(three, at: point, backdrop).levels[0].surface.panel, start = now
            for shape in LoomMenuBubble(fromScale: 0.42, restingRadius: 12, size: panel.bounds.size).frames {
                pass(start + shape.fraction * LoomMenuBubble.duration - now)
                check(panel, grewTo: shape.scale, from: point)
                XCTAssertEqual(panel.shownOpacity, Double(shape.opacity), accuracy: 1e-6)
                let corners = panel.subviews.map(\.shownCornerRadius) + panel.paintedOverlays.dropFirst().map(\.shownCornerRadius)
                XCTAssertEqual(corners.count, backdrop == .blur ? 5 : 4)
                for corner in corners.dropLast() { XCTAssertEqual(corner, shape.radius, accuracy: 1e-6) }
                XCTAssertEqual(try XCTUnwrap(corners.last), shape.radius + 0.5, accuracy: 1e-6)
            }
            pass(0.01)
            XCTAssertEqual(panel.shownFrame, panel.frame)
            XCTAssertEqual(panel.shownOpacity, 1)
            XCTAssertEqual(panel.subviews.map(\.shownCornerRadius), panel.subviews.map { _ in 12 })
        }
    }

    func testASubmenuOpensWhereItsRowComesToRestInAMenuThatScrolls() throws {
        defer { LoomPortableInput.shared.reducesMotion = false }
        let source = Self.source.replacingOccurrences(of: "VStack(", with: "ScrollView { VStack(").replacingOccurrences(of: "}.frame(width: 160)", with: "} }.frame(width: 160, height: 280)")
        for row in [12, 20] {
            var places: [CGRect] = []
            for reducesMotion in [true, false] {
                LoomPortableInput.shared.reducesMotion = reducesMotion
                let menu = try open((0..<30).map { LoomMenuEntry(title: "\($0)", submenu: $0 == row ? three : []) }, of: source), content = menu.levels[0].content
                menu.presentSubmenu(from: menu.levels[0], row: row)
                XCTAssertEqual(content.scrollFlight(of: try XCTUnwrap(content.firstScroll())) == nil, reducesMotion)
                places.append(menu.levels[1].frame)
            }
            XCTAssertEqual(places[1], places[0], "\(row)")
        }
    }

    func testASubmenuGrowsOutOfItsRow() throws {
        let menu = try open([LoomMenuEntry(title: "Pin"), LoomMenuEntry(title: "Mute", submenu: three)]), content = menu.levels[0].content
        menu.presentSubmenu(from: menu.levels[0], row: 1)
        let panel = menu.levels[1].surface.panel, row = content.convert(content.rect(of: try XCTUnwrap(content.element(id: "menu.1"))), to: nil)
        check(panel, grewTo: 0.55, from: CGPoint(x: 0, y: row.midY))
        pass(0.1)
        let shape = try XCTUnwrap(LoomMenuBubble.frame(at: 0.1, fromScale: 0.55, restingRadius: 12, size: panel.bounds.size))
        check(panel, grewTo: shape.scale, from: CGPoint(x: 0, y: row.midY))
        pass(0.3)
        check(panel, grewTo: 1, from: .zero)
    }

    func testThePanelAboveAMenuSpringsOutOfThePointer() throws {
        let strip = LoomHostView(frame: CGRect(x: 0, y: 0, width: 260, height: 40)), point = CGPoint(x: 80, y: 150), spring = LoomSpringCurve(mass: 5, stiffness: 900, damping: 88, settlingIn: 0.28)
        _ = try open(three, at: point, under: strip)
        let panel = try XCTUnwrap(strip.superview), start = now
        for _ in 0..<28 {
            let time = now - start, fade = LoomTimingCurve(.named("easeOut")).value(at: time / 0.2)
            check(panel, grewTo: 1 - 0.8 * spring.remaining(at: time), from: CGPoint(x: point.x, y: 1000))
            XCTAssertEqual(panel.shownOpacity, 0.1 + 0.9 * fade, accuracy: 1e-4)
            pass(0.01)
        }
        pass(0.01)
        check(panel, grewTo: 1, from: .zero)
    }

    func testAGrowingMenuTakesThePointerWhereItsRowsRestAndClosesFromWhatIsShown() throws {
        let menu = try open(three), panel = menu.levels[0].surface.panel, rest = shown(menu)
        func opacity() -> Double { sequence(first: panel as LoomHostView) { $0.superview }.reduce(1) { $0 * $1.shownOpacity } }
        pass(0.03)
        let frame = panel.shownFrame, seen = opacity()
        XCTAssertLessThan(frame.height, 70)
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: rest.midX, y: rest.minY + 70)))
        XCTAssertEqual(menu.levels[0].hovered, 2)
        menu.close()
        XCTAssertEqual(panel.shownFrame, frame)
        XCTAssertEqual(opacity(), seen, accuracy: 1e-6)
        pass(0.1)
        XCTAssertGreaterThan(panel.shownFrame.height, frame.height)
        XCTAssertEqual(opacity(), 0.5, accuracy: 1e-6)
        pass(0.11)
        XCTAssertNil(panel.window)
    }

    func testAMenuOfAButtonAndAMenuOfASkinOnlyFade() throws {
        let menus: [(LoomMenuPresenter.AppearMode, LoomMenuMotion?, Double, Double)] = [(.hover, nil, 0.1, 0.2), (.click, LoomMenuMotion(show: 0.4, hide: nil), 0, 0.4)]
        for (mode, motion, start, seconds) in menus {
            LoomMenuPanel.motion = motion
            let panel = try open(three, by: mode).levels[0].surface.panel
            XCTAssertEqual(panel.shownOpacity, start, accuracy: 1e-6)
            pass(seconds / 2)
            XCTAssertEqual(panel.shownOpacity, start + (1 - start) * LoomTimingCurve(.named("easeOut")).value(at: 0.5), accuracy: 1e-4)
            XCTAssertEqual(panel.shownFrame, panel.frame)
            pass(seconds / 2 + 0.01)
            XCTAssertEqual(panel.shownOpacity, 1)
        }
    }

    func testInARightToLeftInterfaceAMenuAndItsSubmenuOpenToTheLeft() throws {
        LoomView.setInterfaceRightToLeft(true)
        defer { LoomView.setInterfaceRightToLeft(false) }
        let menu = try open([LoomMenuEntry(title: "Mute", submenu: three), LoomMenuEntry(title: "Pin")], at: CGPoint(x: 500, y: 50))
        menu.presentSubmenu(from: menu.levels[0], row: 0)
        XCTAssertLessThan(shown(menu).midX, 500)
        XCTAssertLessThan(shown(menu, 1).maxX, shown(menu).midX)
        XCTAssertEqual(menu.levels.map(\.content.userInterfaceLayoutDirection), [.rightToLeft, .rightToLeft])
    }

    func testLosingTheWindowClosesTheMenu() throws {
        _ = try open(three)
        window.isKeyWindow = false
        XCTAssertEqual(closed, 1)
        window.isKeyWindow = true
        _ = try open(three)
        LoomPortableInput.shared.isActive = false
        XCTAssertEqual(closed, 2)
        LoomPortableInput.shared.isActive = true
    }

    func testNarrowTopPanelIsCenteredHorizontallyInPortableWindow() throws {
        let strip = LoomHostView(frame: CGRect(x: 0, y: 0, width: 120, height: 40))
        let menu = try open(three, at: CGPoint(x: 80, y: 150))
        let window = try XCTUnwrap(menu.windows.first)
        window.addTopPanel(strip, frame: CGRect(x: 40, y: 180, width: 200, height: 80), inset: 20, below: menu.levels[0].surface)
        XCTAssertEqual(strip.frame, CGRect(x: 40, y: 20, width: 120, height: 40))
    }

    func testPortablePanelClipsContentHitsToCollapsedBackdrop() {
        let content = LoomHostView(frame: CGRect(x: 0, y: 0, width: 160, height: 80))
        let panel = LoomMenuPanel(content: content, backdrop: .veil, fill: .white)
        panel.clipsContentHitsToReveal = true
        panel.bodyRect = panel.bounds
        panel.backdropRect = CGRect(x: 40, y: 20, width: 80, height: 40)
        XCTAssertTrue(panel.hitTest(CGPoint(x: 10, y: 10)) === panel)
        XCTAssertTrue(panel.hitTest(CGPoint(x: 60, y: 30)) === content)
    }
}

final class PortableDocumentModalTests: HeldMotionTestCase {

    private static let chrome = """
    state requested = nil
    state bw = 0
    state bh = 0
    state footer = nil
    state moves = nil
    state morphing = false
    state full = false
    state blur = false
    state dimAlpha = 0.3
    state blurShown = true
    state entrance = nil
    func frames(duration, curve, opacity, x, y, scale, scaleX, scaleY) = ["duration": duration, "curve": curve, "opacity": opacity, "x": x, "y": y, "scale": scale, "scaleX": scaleX, "scaleY": scaleY]
    func still() = frames(0.01, "linear", [], [], [], [], [], [])
    func fade(duration, from, to) = frames(duration, "linear", [from, to], [], [], [], [], [])
    func move(n, done, dim, box, chrome, content) = ["n": n, "done": done, "dim": dim, "box": box, "chrome": chrome, "content": content]
    func run() = moves == nil ? 0 : moves.n
    func openMotion(steps, layer, n) = layer != nil
        ? move(n, "box", still(), fade(0.8, 0, 1), fade(0.2, 0, 1), still())
        : move(n, "chrome", still(), count(steps) == 0 ? still() : frames(0.8, "linear", [0, 1], [40, 0], [20, 0], [0.5, 1], [], []), fade(0.2, 0, 1), still())
    func closeMotion(kind, layer, n) = layer != nil
        ? move(n, "box", still(), fade(0.8, 1, 0), fade(0.2, 1, 0), still())
        : move(n, "box", still(), frames(0.8, "linear", [1, 0], [0, 20], [0, 10], [1, 0.75], [], []), fade(0.2, 1, 0), still())
    on present(steps, layer) { entrance = steps; moves = openMotion(steps, layer, run() + 1) }
    on dismiss(kind, layer) { moves = closeMotion(kind, layer, run() + 1) }
    ZStack {
        Spacer().fillWidth().fillHeight().onTap { emit("background", x, y) }.id("modal.dim")
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.id("modal.container")
        Spacer().frame(width: 0, height: 0)
            .keyframes(opacity: moves == nil ? [] : moves.box.opacity, x: moves == nil ? [] : moves.box.x, y: moves == nil ? [] : moves.box.y, scale: moves == nil ? [] : moves.box.scale, scaleX: moves == nil ? [] : moves.box.scaleX, scaleY: moves == nil ? [] : moves.box.scaleY, duration: moves == nil ? 0.01 : moves.box.duration, curve: moves == nil ? "linear" : moves.box.curve, restart: run())
            .accessibility(role: "none").id("modal.motion.box")
        Spacer().frame(width: 0, height: 0)
            .keyframes(opacity: moves == nil ? [] : moves.chrome.opacity, duration: moves == nil ? 0.01 : moves.chrome.duration, curve: moves == nil ? "linear" : moves.chrome.curve, restart: run())
            .accessibility(role: "none").id("modal.motion.chrome")
        Spacer().frame(width: 0, height: 0)
            .keyframes(opacity: moves == nil ? [] : moves.content.opacity, duration: moves == nil ? 0.01 : moves.content.duration, curve: moves == nil ? "linear" : moves.content.curve, restart: run())
            .accessibility(role: "none").id("modal.motion.content")
    }.frame(width: bw, height: bh)
    """
    private static let boxChrome = """
    state requested = nil
    state bw = 0
    state bh = 0
    state moves = nil
    func frames(duration, opacity, x, y, scale) = ["duration": duration, "curve": "linear", "opacity": opacity, "x": x, "y": y, "scale": scale]
    func move(n, done, box, chrome) = ["n": n, "done": done, "box": box, "chrome": chrome]
    func run() = moves == nil ? 0 : moves.n
    on present(steps, layer) { moves = move(run() + 1, "box", count(steps) == 0 ? frames(0.8, [], [], [], []) : frames(0.8, [], [40, 0], [], [0.5, 1]), frames(0.2, [], [], [], [])) }
    on dismiss(kind, layer) { moves = move(run() + 1, "box", frames(0.8, [1, 0], [0, 20], [0, 10], [1, 0.75]), frames(0.2, [1, 0], [], [], [])) }
    ZStack {
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.id("modal.container")
        Spacer().frame(width: 0, height: 0)
            .keyframes(opacity: moves == nil ? [] : moves.box.opacity, x: moves == nil ? [] : moves.box.x, y: moves == nil ? [] : moves.box.y, scale: moves == nil ? [] : moves.box.scale, duration: moves == nil ? 0.01 : moves.box.duration, curve: moves == nil ? "linear" : moves.box.curve, restart: run())
            .accessibility(role: "none").id("modal.motion.box")
        Spacer().frame(width: 0, height: 0)
            .keyframes(opacity: moves == nil ? [] : moves.chrome.opacity, duration: moves == nil ? 0.01 : moves.chrome.duration, curve: moves == nil ? "linear" : moves.chrome.curve, restart: run())
            .accessibility(role: "none").id("modal.motion.chrome")
    }.frame(width: bw, height: bh)
    """
    private let window = LoomViewWindow(size: CGSize(width: 800, height: 600))
    private var content: TestModalContent!

    override func setUpWithError() throws {
        content = TestModalContent(try LoomCompiler.compile(Self.chrome))
    }

    override func tearDown() {
        for modal in LoomDocumentModal.presented { modal.dismiss(.noneDelayed(duration: 0)) }
        super.tearDown()
    }

    private func present(animated: Bool = true, isOverlay: Bool = false) -> LoomDocumentModal {
        let modal = LoomDocumentModal(content: content, window: window, animated: animated, isOverlay: isOverlay)
        modal.show()
        return modal
    }

    func testAModalOpensCentredFadesInAndTakesFocus() {
        let modal = present()
        XCTAssertTrue(LoomDocumentModal.presented.contains { $0 === modal })
        XCTAssertTrue(modal.isPresented(in: window))
        XCTAssertEqual(modal.rootView.containerFrame, CGRect(x: 250, y: 200, width: 300, height: 200))
        XCTAssertEqual(content.view.convert(content.view.bounds, to: nil), CGRect(x: 250, y: 200, width: 300, height: 200))
        XCTAssertTrue(window.focusTarget === content.view)
        XCTAssertLessThan(modal.rootView.shownOpacity, 0.1)
        XCTAssertFalse(content.events.contains("didAppear"))
        pass(1)
        XCTAssertEqual(modal.rootView.shownOpacity, 1)
        XCTAssertTrue(content.events.contains("didAppear"))
    }

    func testAModalOpensBelowAnOverlayOfItsWindow() {
        let overlay = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 100, height: 50), in: window.root, animated: false, options: [.overlay])
        let modal = present(animated: false), order = window.root.subviews
        XCTAssertTrue(order.last === overlay && order.contains { $0 === modal.rootView })
        overlay.removeFromSuperview()
    }

    private final class Flight: LoomDocumentModalMorphing {
        let isOpening = true, presentedOpeningFrame: CGRect? = nil
        func retarget(to modal: CGRect, contentSize: CGSize) {}
        func cancel() {}
    }

    func testASheetLeavesOutItsEntranceOnlyWhenItGrowsFromThePictureOfTheControl() throws {
        let host = LoomDocumentModal.host
        defer { LoomDocumentModal.host = host }
        func entrance(from picture: LoomPixelImage?) throws -> Value? {
            LoomDocumentModal.host.snapshot = { picture.map { ($0, CGRect(x: 40, y: 40, width: 100, height: 28)) } }
            content = TestModalContent(try LoomCompiler.compile(Self.chrome))
            let modal = present(), steps = modal.rootView.loomView.runtime.value(of: "entrance")
            modal.dismiss(.noneDelayed(duration: 0))
            pass(5)
            return steps
        }
        let picture = try XCTUnwrap(LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 0, 255])), own = try entrance(from: nil)
        XCTAssertEqual(own?.asList?.isEmpty, false)
        LoomDocumentModal.host.morph = { _ in nil }
        XCTAssertEqual(try entrance(from: picture), own)
        LoomDocumentModal.host.morph = { _ in Flight() }
        XCTAssertEqual(try entrance(from: picture)?.asList, [])
        XCTAssertEqual(try entrance(from: nil), own)
    }

    func testTheBoxFollowsTheDocumentKeyframesAtHalfTime() {
        let modal = present()
        let box = modal.rootView.containerHost
        let rest = modal.rootView.containerFrame
        XCTAssertEqual(rest, CGRect(x: 250, y: 200, width: 300, height: 200))
        XCTAssertEqual(box.shownOpacity, 0, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.5, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.height, 0.5, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 40, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 20, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.width, 150, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.height, 100, accuracy: 0.0001)
        pass(0.4)
        XCTAssertEqual(box.shownOpacity, 0.5, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.height, 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 20, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 10, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.width, 225, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.height, 150, accuracy: 0.0001)
    }

    func testOpeningCompletionFiresOnceAtTheEndOfTheDoneCarrier() throws {
        content = TestModalContent(try LoomCompiler.compile(Self.boxChrome))
        let modal = present()
        let box = modal.rootView.containerHost
        func appeared() -> Int { content.events.filter { $0 == "didAppear" }.count }
        XCTAssertEqual(appeared(), 0)
        pass(0.4)
        XCTAssertEqual(appeared(), 0)
        XCTAssertEqual(box.shownScale.width, 0.75, accuracy: 0.0001)
        pass(0.39)
        XCTAssertEqual(appeared(), 0)
        pass(0.02)
        XCTAssertEqual(appeared(), 1)
        XCTAssertEqual(box.shownScale.width, 1, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame, modal.rootView.containerFrame)
        pass(1)
        XCTAssertEqual(appeared(), 1)
    }

    func testDismissHoldsTheLastFrameUntilTheViewIsRemoved() {
        let modal = present()
        let box = modal.rootView.containerHost
        let rest = modal.rootView.containerFrame
        pass(1)
        XCTAssertEqual(box.shownFrame, rest)
        modal.dismiss()
        pass(0.4)
        XCTAssertNotNil(modal.rootView.view.superview)
        XCTAssertNotNil(modal.content)
        XCTAssertEqual(box.shownOpacity, 0.5, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.875, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 10, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 5, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.width, rest.width * 0.875, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.height, rest.height * 0.875, accuracy: 0.0001)
        pass(0.39)
        XCTAssertNotNil(modal.rootView.view.superview)
        XCTAssertGreaterThan(box.shownOpacity, 0)
        pass(0.02)
        XCTAssertNil(modal.rootView.view.superview)
        XCTAssertNil(modal.content)
        XCTAssertEqual(content.events.suffix(3), ["willDisappear", "didDisappear", "detach"])
        XCTAssertEqual(box.shownOpacity, 0, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.height, 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 20, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 10, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.width, rest.width * 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.height, rest.height * 0.75, accuracy: 0.0001)
    }

    func testDismissDuringOpeningCutsTheOpeningAndCallsBackOnce() {
        let modal = present()
        let box = modal.rootView.containerHost
        let rest = modal.rootView.containerFrame
        pass(0.1)
        XCTAssertGreaterThan(box.shownOpacity, 0)
        XCTAssertLessThan(box.shownOpacity, 1)
        XCTAssertLessThan(box.shownScale.width, 1)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 0)
        modal.dismiss()
        XCTAssertTrue(modal.isClosing)
        XCTAssertEqual(box.shownOpacity, 1, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 1, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame, rest)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 0)
        pass(0.4)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 0)
        XCTAssertEqual(modal.rootView.shownOpacity, 0, accuracy: 0.0001)
        XCTAssertEqual(box.shownOpacity, 0.5, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.875, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 10, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 5, accuracy: 0.0001)
        XCTAssertNotNil(modal.rootView.view.superview)
        pass(0.39)
        XCTAssertNotNil(modal.rootView.view.superview)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 0)
        pass(0.02)
        XCTAssertNil(modal.rootView.view.superview)
        XCTAssertNil(modal.content)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 0)
        XCTAssertEqual(content.events.filter { $0 == "didDisappear" }.count, 1)
        XCTAssertEqual(content.events.filter { $0 == "detach" }.count, 1)
        XCTAssertEqual(box.shownOpacity, 0, accuracy: 0.0001)
        XCTAssertEqual(box.shownScale.width, 0.75, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midX - rest.midX, 20, accuracy: 0.0001)
        XCTAssertEqual(box.shownFrame.midY - rest.midY, 10, accuracy: 0.0001)
    }

    func testReducedMotionLeavesTheBoxStillAsTheDocumentAnswers() {
        let previous = LoomDocumentModal.host.reduceMotion
        defer { LoomDocumentModal.host.reduceMotion = previous }
        LoomDocumentModal.host.reduceMotion = { true }
        let modal = present()
        let box = modal.rootView.containerHost
        let rest = modal.rootView.containerFrame
        XCTAssertTrue(modal.rootView.isAnimatingKeyframes)
        XCTAssertFalse(box.isAnimatingKeyframes)
        XCTAssertEqual(box.shownFrame, rest)
        XCTAssertEqual(box.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(box.shownOpacity, 1)
        XCTAssertEqual(modal.rootView.shownOpacity, 0, accuracy: 0.0001)
        pass(0.1)
        XCTAssertEqual(box.shownFrame, rest)
        XCTAssertEqual(box.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(box.shownOpacity, 1)
        XCTAssertEqual(modal.rootView.shownOpacity, 0.5, accuracy: 0.0001)
        pass(0.11)
        XCTAssertEqual(box.shownFrame, rest)
        XCTAssertEqual(box.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(box.shownOpacity, 1)
        XCTAssertEqual(modal.rootView.shownOpacity, 1)
        XCTAssertFalse(modal.rootView.isAnimatingKeyframes)
        XCTAssertEqual(content.events.filter { $0 == "didAppear" }.count, 1)
    }

    func testEscapeClosesTheTopModalOnly() throws {
        let below = present(animated: false)
        let first = content!
        content = TestModalContent(try LoomCompiler.compile(Self.chrome))
        let top = present(animated: false)
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53)))
        XCTAssertTrue(top.isClosing)
        XCTAssertFalse(below.isClosing)
        pass(1)
        XCTAssertNil(content.view.window)
        XCTAssertEqual(content.events.suffix(3), ["willDisappear", "didDisappear", "detach"])
        XCTAssertNotNil(first.view.window)
        XCTAssertEqual(LoomDocumentModal.presented.count, 1)
    }

    func testEscapeReturnsToTheLowerModalThenToTheEditorAndItsSelection() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let editor = LoomTypesetEditor()
        editor.attach(to: view)
        let paste = LoomTypesetEditor.pastesText
        defer { editor.detach(); LoomTypesetEditor.pastesText = paste }
        window.makeFirstResponder(view)
        editor.paste("a draft")
        editor.select(NSRange(location: 2, length: 5))
        let below = present(animated: false)
        content = TestModalContent(content.chrome)
        let top = present(animated: false)
        XCTAssertTrue(window.focusTarget === content.view)
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53)))
        pass(1)
        XCTAssertTrue(top.isClosing)
        XCTAssertTrue(window.focusTarget === below.content?.view)
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53)))
        pass(1)
        XCTAssertTrue(below.isClosing)
        let input = try XCTUnwrap(window.focusedTextInput?.documentTextInput)
        LoomTypesetEditor.pastesText = { "message" }
        XCTAssertTrue(input.performCommand("paste:"))
        XCTAssertEqual(editor.string, "a message")
    }

    func testTwoEscapesBeforeTheAnimationsFinishReturnToTheOriginalField() {
        let field = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(field)
        window.makeFirstResponder(field)
        let first = present(animated: false)
        content = TestModalContent(content.chrome)
        let second = present(animated: false)
        for _ in 1...2 { XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53))) }
        XCTAssertTrue(second.isClosing && first.isClosing)
        XCTAssertTrue(window.focusTarget === field, "what is typed while they close goes to the field")
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 36)), "but not a Return")
        pass(1)
        XCTAssertTrue(window.focusTarget === field)
        XCTAssertFalse(window.send(HostEvent(.keyDown, in: window, key: 36)))
    }

    func testClearingFocusForAModalRestoresTheDocumentFieldOnlyWhileEnabled() throws {
        let document = try LoomCompiler.compile("""
        state name = ""
        state locked = false
        TextField(text: $name).disabled(locked).id("field")
        """)
        let view = LoomView(document: document, frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        for locked in [false, true] {
            XCTAssertTrue(view.focusField(id: "field"))
            content = TestModalContent(content.chrome)
            content.modalTraits.focus = false
            let modal = present(animated: false)
            XCTAssertNil(window.focusTarget)
            modal.dismiss()
            view.runtime.set("locked", .bool(locked))
            view.updateNow()
            pass(1)
            XCTAssertEqual(view.focusedFieldId, locked ? nil : "field")
        }
    }

    func testDismissalDoesNotFocusAnotherEditorInTheSameView() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let first = LoomTypesetEditor(), replacement = LoomTypesetEditor()
        first.attach(to: view)
        window.makeFirstResponder(view)
        let modal = present(animated: false)
        modal.dismiss()
        first.detach()
        replacement.attach(to: view)
        defer { replacement.detach() }
        pass(1)
        XCTAssertNil(window.focusedTextInput)
    }

    func testDismissalRespectsFocusChosenDuringTheAnimation() {
        let field = LoomHostView(frame: window.root.bounds), next = LoomHostView(frame: window.root.bounds)
        [field, next].forEach(window.root.addSubview)
        window.makeFirstResponder(field)
        let modal = present(animated: false)
        modal.dismiss()
        XCTAssertFalse(window.focusTarget === field)
        window.makeFirstResponder(next)
        pass(1)
        XCTAssertTrue(window.focusTarget === next)
    }

    func testDismissalSkipsHiddenDetachedAndInactiveFields() {
        let other = LoomViewWindow(size: window.root.bounds.size)
        let field = LoomHostView(frame: window.root.bounds)
        for change: () -> Void in [
            { field.isHidden = true },
            { field.removeFromSuperview() },
            { other.root.addSubview(field) },
            { self.window.isKeyWindow = false }
        ] {
            field.isHidden = false
            window.root.addSubview(field)
            window.makeFirstResponder(field)
            content = TestModalContent(content.chrome)
            let modal = present(animated: false)
            modal.dismiss()
            change()
            pass(1)
            XCTAssertNil(window.focusTarget)
            XCTAssertNil(other.focusTarget)
        }
    }

    func testPreservingFocusAndPassivePreviewsLeaveItAloneOnDismissal() {
        let field = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(field)
        for all in [true, false] {
            window.makeFirstResponder(field)
            content = TestModalContent(content.chrome)
            (content.modalTraits.focus, content.modalTraits.handlesAllEvents) = (nil, all)
            let modal = present(animated: false)
            XCTAssertTrue(window.focusTarget === field)
            window.makeFirstResponder(nil)
            modal.dismiss()
            pass(1)
            XCTAssertNil(window.focusTarget)
        }
    }

    func testAClosingModalReturnsTheFocusUnderANoticeButNotUnderAReplacementModal() {
        let field = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(field)
        for (isNotice, comesFirst) in [(true, false), (true, true), (false, false)] {
            window.makeFirstResponder(field)
            let closing = present(animated: false)
            if !comesFirst { closing.dismiss() }
            content = TestModalContent(content.chrome)
            (content.modalTraits.focus, content.modalTraits.redirectsMouse) = (isNotice ? nil : false, isNotice)
            let next = present(animated: false, isOverlay: isNotice)
            closing.dismiss()
            pass(1)
            XCTAssertTrue(!next.isClosing && window.focusTarget === (isNotice ? field : nil))
            content = TestModalContent(content.chrome)
        }
    }

    func testAModalResizesAndFollowsItsWindow() {
        let modal = present(animated: false)
        modal.resize(to: CGSize(width: 400, height: 300), animated: false)
        XCTAssertEqual(content.view.convert(content.view.bounds, to: nil), CGRect(x: 200, y: 150, width: 400, height: 300))
        window.root.frame.size = CGSize(width: 1000, height: 700)
        XCTAssertEqual(modal.rootView.containerFrame, CGRect(x: 300, y: 200, width: 400, height: 300))
    }

    func testTheContentIsInFrontOfTheBackdropAndTheRestReachesIt() {
        let modal = present(animated: false)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 400, y: 300)) === content.view)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 20, y: 20)) === modal.rootView.loomView)
        modal.rootView.loomView.click(at: CGPoint(x: 20, y: 20))
        XCTAssertTrue(content.events.contains { $0.lowercased().contains("background") }, "\(content.events)")
    }

    func testComposingTextKeepsDocumentModalOpenOnEscapeAndEnter() throws {
        let modal = present(animated: false)
        let editorView = try view("Rect().fillWidth().fillHeight()")
        let editor = LoomTypesetEditor()
        editor.attach(to: editorView)
        content.view.addSubview(editorView)
        window.makeFirstResponder(editorView)
        editor.mark("か", selecting: NSRange(location: 1, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(window.isComposing)
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53)))
        XCTAssertFalse(modal.isClosing)
        XCTAssertFalse(content.events.contains("askEscape"))
        XCTAssertEqual(editor.markedRange.location, NSNotFound)
        XCTAssertFalse(window.isComposing)

        editor.mark("か", selecting: NSRange(location: 1, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        _ = window.send(HostEvent(.keyDown, in: window, key: 36))
        XCTAssertFalse(content.events.contains("askReturn"))
        XCTAssertFalse(modal.isClosing)

        let system = TestWindowSystem()
        system.isComposingText = true
        window.system = system
        window.makeFirstResponder(content.view)
        XCTAssertTrue(window.isComposing)
        XCTAssertFalse(window.send(HostEvent(.keyDown, in: window, key: 36)))
        XCTAssertFalse(window.send(HostEvent(.keyDown, in: window, key: 53)))
        XCTAssertFalse(content.events.contains("askReturn"))
        XCTAssertFalse(modal.isClosing)
        system.isComposingText = false
        XCTAssertFalse(window.isComposing)
        _ = window.send(HostEvent(.keyDown, in: window, key: 36))
        XCTAssertTrue(content.events.contains("askReturn"))
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 53)))
        XCTAssertTrue(modal.isClosing)
        editor.detach()
    }

    func testDismissalFlightTakesOverViewAndMovesLayerToTarget() throws {
        let flightChrome = try LoomCompiler.compile("""
        state requested = [200, 120]
        state bw = 0
        state bh = 0
        state moves = nil
        state flight = nil
        on dismiss(kind, layer) { moves = ["done": "chrome"] }
        on fly(steps) { flight = steps }
        ZStack(alignment: .topLeading) {
            VStack {
                Media("modal:content").fillWidth().fillHeight().id("modal.content")
            }.frame(width: requested[0], height: requested[1]).id("modal.container")
            Rect().frame(width: 1, height: 1).keyframes(opacity: moves == nil ? [] : [1, 0], duration: 0.05).id("modal.motion.chrome")
            Rect().frame(width: 1, height: 1).keyframes(x: flight == nil ? [] : [0, 5], duration: 0.05).id("modal.motion.flight")
        }.frame(width: bw, height: bh)
        """)
        content = TestModalContent(flightChrome)
        let viewModal = present(animated: false)
        let box = LoomHostView(frame: CGRect(x: 50, y: 60, width: 200, height: 100))
        let card = LoomHostView(frame: CGRect(x: 10, y: 20, width: 60, height: 30))
        window.root.addSubview(box)
        box.addSubview(card)
        let shown = card.convert(card.bounds, to: nil), target = CGRect(x: 0, y: 0, width: 20, height: 10)
        let modalView = viewModal.rootView.view, start = card.convert(card.bounds, to: modalView)
        viewModal.dismiss(.scaleToRect(target, card))
        XCTAssertTrue(card.superview === modalView)
        XCTAssertEqual(card.convert(card.bounds, to: nil), shown)
        XCTAssertEqual(viewModal.rootView.value("flight"), LoomDocumentModal.flight(start, target)[0])
        XCTAssertNotNil(card.layer?.keyframes)
        pass(0.025)
        XCTAssertGreaterThan(card.layer?.shownFrame.minX ?? 0, start.minX)
        pass(1)
        XCTAssertNil(viewModal.content)

        content = TestModalContent(flightChrome)
        let layerModal = present(animated: false)
        let source = LoomHostView(frame: CGRect(x: 50, y: 60, width: 200, height: 100)), layer = SimpleLayer()
        window.root.addSubview(source)
        let place = CGRect(x: 10, y: 20, width: 60, height: 30), destination = CGRect(x: 5, y: 6, width: 20, height: 10)
        let layerStart = source.convert(place, to: layerModal.rootView.view)
        layerModal.dismiss(.scaleLayerToRect(destination, layer, source, place))
        XCTAssertTrue(layer.superlayer === layerModal.rootView.layer)
        XCTAssertEqual(layer.frame, layerStart)
        XCTAssertEqual(layer.anchorPoint, .zero)
        XCTAssertEqual(layerModal.rootView.value("flight"), LoomDocumentModal.flight(layerStart, destination)[0])
        XCTAssertNotNil(layer.keyframes)
        pass(0.025)
        XCTAssertGreaterThan(layer.shownFrame.minX, layerStart.minX)
        pass(1)
        XCTAssertNil(layerModal.content)
    }

    func testOpeningNonPassiveModalResetsArrowCursor() {
        let kept = LoomModalMorph.arrowCursor
        defer { LoomModalMorph.arrowCursor = kept }
        var resets = 0
        LoomModalMorph.arrowCursor = { resets += 1 }
        content.modalTraits.handlesAllEvents = false
        content.modalTraits.focus = nil
        let preview = present(animated: false)
        XCTAssertEqual(resets, 0)
        preview.dismiss(.noneDelayed(duration: 0))
        pass(1)
        content = TestModalContent(content.chrome)
        _ = present(animated: false)
        XCTAssertEqual(resets, 1)
    }
}
#endif

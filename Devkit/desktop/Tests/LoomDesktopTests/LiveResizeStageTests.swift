@testable import LoomDesktop
import LoomCompiler
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class LiveResizeStageTests: DesktopTextTestCase {
    private struct Row: Equatable {
        let id: String, frame: CGRect
    }

    private final class Page {
        let window = LoomViewWindow(size: CGSize(width: 420, height: 400)), view: LoomView, stage: DesktopStage, divider: LoomSplit.Host?
        var size = CGSize(width: 420, height: 400)

        init(_ container: String, anchor: String = "", divider: Bool = false) throws {
            view = LoomView(document: try LoomCompiler.compile("""
            ScrollView\(anchor) { \(container)(spacing: 0) { for i in range(120) key i {
                Text("Message \\(i) with enough words to wrap across several lines of a narrow window, and a few more of them").padding(h: 12, v: 8).fillWidth().id("row\\(i)")
            } } }.fillWidth().fillHeight().id("chat")
            """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
            view.autoresizingMask = [.width, .height]
            window.root.addSubview(view)
            stage = try DesktopStage(window, title: "Chat")
            self.divider = divider ? LoomSplit.Host() : nil
            for _ in 0 ..< 4 { draw() }
        }

        var rows: [Row] { (0 ..< 120).compactMap { i in view.element(id: "row\(i)").map { Row(id: "row\(i)", frame: view.rect(of: $0)) } } }
        var shown: [Row] { rows.filter { $0.frame.maxY > 0.5 && $0.frame.minY < 399.5 } }
        var waiting: Int { rows.filter { $0.frame.width != view.frame.width }.count }

        func draw() {
            stage.arrange(in: size, scale: 1, time: 0)
            stage.screen.frame(size, scale: 1, time: 0)
        }

        func scroll(by distance: CGFloat) throws {
            for _ in 0 ..< 10 {
                view.scroll(try XCTUnwrap(view.element(id: "chat")), by: distance / 10)
                draw()
            }
        }

        func resize(to width: CGFloat) {
            divider?.beginHandleLiveResize(in: view)
            for step in stride(from: view.frame.width, through: width, by: view.frame.width > width ? -4 : 4) {
                if divider == nil { size.width = step } else { view.frame.size.width = step }
                draw()
            }
        }

        func end() {
            if let divider { divider.endHandleLiveResize() } else { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.35)) }
        }
    }

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
    }

    private func assertFresh(_ page: Page, _ rows: KeyPath<Page, [Row]>, _ message: String, line: UInt = #line) {
        let before = page[keyPath: rows]
        page.view.runtime.invalidateAllLayout()
        page.view.updateNow()
        XCTAssertFalse(before.isEmpty, message, line: line)
        XCTAssertEqual(before, page[keyPath: rows], message, line: line)
    }

    func testFarRowsWaitForTheEndOfAResizeAndTheShownOnesStayRight() throws {
        for (container, divider) in [("List", false), ("List", true), ("VStack", false), ("VStack", true)] {
            let page = try Page(container, divider: divider), message = "\(container) \(divider)"
            try page.scroll(by: 2000)
            for (width, distance) in [(300, 1200), (360, -2400), (320, 0)] as [(CGFloat, CGFloat)] {
                page.resize(to: width)
                XCTAssertTrue(page.view.isLiveResizing, message)
                XCTAssertGreaterThan(page.waiting, 0, message)
                try page.scroll(by: distance)
                assertFresh(page, \.shown, message)
                let top = try XCTUnwrap(page.shown.first)
                page.end()
                XCTAssertFalse(page.view.isLiveResizing, message)
                XCTAssertEqual(page.waiting, 0, message)
                XCTAssertEqual(page.shown.first?.id, top.id, message)
                XCTAssertEqual(try XCTUnwrap(page.shown.first).frame.minY, top.frame.minY, accuracy: 0.5, message)
                assertFresh(page, \.rows, message)
            }
        }
    }

    func testAChatAtItsBottomStaysThere() throws {
        for container in ["List", "VStack"] {
            let page = try Page(container, anchor: "(anchor: .bottom)")
            for width: CGFloat? in [420, 380, 300, 360, nil] {
                if let width { page.resize(to: width) } else { page.end() }
                XCTAssertEqual(try XCTUnwrap(page.rows.last).frame.maxY, 400, accuracy: 0.5, container)
            }
        }
    }
}

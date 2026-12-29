import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class PageMeasurementTests: XCTestCase {
    func testFirstLocalizedMeasurementUsesPageFormatting() throws {
        let document = try LoomCompiler.compile(#"Text(l10n("welcome", "Sam")).id("title")"#)
        let environment = DefaultEnvironment(strings: ["welcome": "Hello %@"])
        let text = TextSystem(theme: .light)
        var title: String?
        let size = text.inspectLayout(document: document, state: [:], environment: environment, trust: .app, maxWidth: 180) { id, _, _, label, _ in
            if id == "title" { title = label }
        }
        XCTAssertEqual(title, "Hello Sam")
        XCTAssertGreaterThan(try XCTUnwrap(size).height, 0)
    }

    func testProposalsUseTheRequestingTextMeasurer() throws {
        let page = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(#"Text("Title")"#), trust: .app))
        let sizes = [14, 25].map { CGSize(width: 50, height: $0) }
        let engines = sizes.map { LoomHostLayout(measurer: FixedTextMeasurer(text: $0)) }
        for i in [0, 1, 0] { XCTAssertEqual(engines[i].proposedSize(page, CGSize(width: 200, height: 60)), sizes[i]) }
    }

    func testWorkerCannotMeasureALivePageOrBorrowItsLastSize() throws {
        let document = try LoomCompiler.compile(#"Rect().fillWidth().height(43).id("box")"#)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        let layout = LoomHostLayout(measurer: TextSystem(theme: .light)), limit = CGSize(width: 90, height: 70)
        let session = try XCTUnwrap(runtime.pageSession), page = try XCTUnwrap(session.handle)
        XCTAssertTrue(session.render([.int(150), .int(90), .int(1), .int(1), .int(1), .int(0), .null, .int(0)], []))
        XCTAssertNil(page.pageRect("box", false, false))
        let shown = try page.present(page.scope(), success: true)
        XCTAssertEqual(page.pageRect("box", false, false)?.size, CGSize(width: 150, height: 90))
        let size = layout.proposedSize(runtime, limit)
        XCTAssertEqual(size, CGSize(width: 90, height: 43))
        XCTAssertEqual(page.pageRect("box", false, false)?.size, CGSize(width: 150, height: 90))
        let done = expectation(description: "isolated measurement"), calls = layout.measureCount
        Thread.detachNewThread {
            XCTAssertEqual(layout.proposedSize(runtime, limit), .zero)
            XCTAssertEqual(layout.measurePage(runtime, limit), .zero)
            guard let isolated = LoomHeadlessPage.open(document: document, trust: .app) else { done.fulfill(); return XCTFail("isolated page") }
            XCTAssertEqual(LoomHostLayout(measurer: TextSystem(theme: .light)).proposedSize(isolated, limit), size)
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
        XCTAssertEqual(layout.measureCount, calls)
        XCTAssertEqual(try page.scope(presented: true).revision, shown.revision)
        XCTAssertEqual(page.pageRect("box", false, false)?.size, CGSize(width: 150, height: 90))
        XCTAssertEqual(layout.proposedSize(runtime, limit), size)
    }

    func testRepeatedRowNamesResolveOnlyInTheSelectedList() throws {
        let list = #"ScrollView { List(spacing: 0) { for i in range(80) key i { Rect().frame(width: 32, height: 40).id("part") } } }.frame(width: 100, height: 90)"#
        let document = try LoomCompiler.compile("HStack(spacing: 0) { \(list).id(\"left\") \(list).id(\"right\") }")
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        let session = try XCTUnwrap(runtime.pageSession), page = try XCTUnwrap(session.handle)
        XCTAssertTrue(session.render([.int(200), .int(90), .int(1), .int(1), .int(1), .int(0), .null, .int(0)], []))
        let stamp = try page.present(page.scope(), success: true)
        var anchor = page.observe([.string("popoverAnchor"), .string("right"), .null, .double(0), .null])
        XCTAssertEqual(anchor?.integer(8), stamp.generation)
        XCTAssertNotNil(anchor?.integer(8))
        XCTAssertEqual(anchor?.rect(), CGRect(x: 100, y: 0, width: 100, height: 90))
        XCTAssertNil(page.observe([.string("popoverAnchor"), .string("part"), .null, .double(0), .null]))
        func part(_ scope: Value) -> CGRect? {
            var reader = page.observe([.string("motionRow"), scope, .int(1), .string("part"), .null, .double(0)])
            guard reader?.integer(8) != nil, let frame = reader?.rect(), reader?.rect() == frame, reader?.isAtEnd == true else { return nil }
            return frame
        }
        XCTAssertNil(part(.null))
        let left = try XCTUnwrap(part(.string("left"))), right = try XCTUnwrap(part(.string("right")))
        XCTAssertEqual(left.offsetBy(dx: 100, dy: 0), right)
        XCTAssertEqual(try page.scope(presented: true).revision, stamp.revision)
    }
}

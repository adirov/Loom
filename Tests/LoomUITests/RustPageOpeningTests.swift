#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class RustPageOpeningTests: VisibleWindowTestCase {
    private struct Opening { let layouts: Int, picture: NSBitmapImageRep, isLive: Bool }

    private let source = """
    state rows = []
    ScrollView {
        LazyVStack(spacing: 4) {
            for row in rows key row.id {
                VStack(spacing: 2, alignment: .leading) {
                    Text(row.title).font(size: 14, weight: "semibold").lineLimit(1)
                    Text(row.text).font(size: 13).lineLimit(2)
                }.padding(6)
            }
        }
    }
    """

    private var rows: [String: Value] {
        ["rows": .list((0 ..< 30).map { i in
            .record(["id": .int(i), "title": .string("Opening \(i) with a title that is cut"),
                     "text": .list([.record(["text": .string("Name \(i): "), "color": .string("accent")]),
                                    .record(["text": .string("the text \(i) of a row that takes two lines and then ends with dots, because the rest has no room")])])])
        })]
    }

    private func open(width: CGFloat = 240, theme: LoomTheme = .light) throws -> Opening {
        weak var closed: LoomView?
        let opening = try autoreleasepool {
            let view = LoomView(document: try LoomCompiler.compile(source), theme: theme, initialState: rows, frame: CGRect(x: 0, y: 0, width: width, height: 300), trust: .app, rendersInitially: false)
            closed = view
            let window = makeWindow(view)
            window.orderFrontRegardless()
            defer { window.contentView = nil; window.close() }
            view.updateNow()
            CATransaction.flush()
            let layouts = view.textSystem.layouts
            return Opening(layouts: layouts, picture: try coreAnimationImage(of: XCTUnwrap(view.layer)), isLive: view.rustPage != nil)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertNil(closed, "nothing but the opening's own cache may keep the layouts")
        XCTAssertTrue(opening.isLive)
        return opening
    }

    private func picture(_ view: LoomView) throws -> Data? {
        view.updateNow()
        CATransaction.flush()
        return try coreAnimationImage(of: XCTUnwrap(view.layer)).tiffRepresentation
    }

    private func bytes(_ opening: Opening) -> Data? { opening.picture.tiffRepresentation }

    override func setUp() {
        super.setUp()
        LoomSharedTextBoxes.shared.removeAll()
    }

    func testAPageOpenedAgainLaysOutNoText() throws {
        let first = try open(), second = try open(), third = try open()
        XCTAssertGreaterThan(first.layouts, 10)
        XCTAssertEqual([second.layouts, third.layouts], [0, 0])
        XCTAssertEqual(bytes(second), bytes(first))
        XCTAssertEqual(bytes(third), bytes(first))
    }

    func testAnotherWidthOrThemeGetsItsOwnLayouts() throws {
        let first = try open(width: 260), narrow = try open(width: 200), dark = try open(width: 260, theme: .dark)
        XCTAssertGreaterThan(narrow.layouts, 0)
        XCTAssertGreaterThan(dark.layouts, 0)
        XCTAssertNotEqual(bytes(dark), bytes(first))
        for _ in 0 ..< 6 { _ = try open(width: 260); _ = try open(width: 200) }
        let again = try open(width: 260), narrowAgain = try open(width: 200), darkAgain = try open(width: 260, theme: .dark)
        XCTAssertEqual([bytes(again), bytes(narrowAgain), bytes(darkAgain)], [bytes(first), bytes(narrow), bytes(dark)])
        XCTAssertEqual([again.layouts, narrowAgain.layouts], [0, 0])
    }

    func testAPageThatChangedItsThemeKeepsItsColorsWhenAnotherOpensInTheOldOne() throws {
        let light = try open(), dark = try open(theme: .dark)
        let stays = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: rows, frame: CGRect(x: 0, y: 0, width: 240, height: 300), trust: .app, rendersInitially: false)
        let window = makeWindow(stays)
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        XCTAssertEqual(try picture(stays), bytes(light))
        stays.theme = .dark
        XCTAssertEqual(try picture(stays), bytes(dark))
        XCTAssertEqual(bytes(try open()), bytes(light))
        stays.setDeveloperRasterScale(3)
        _ = try picture(stays)
        stays.setDeveloperRasterScale(nil)
        XCTAssertEqual(try picture(stays), bytes(dark))
    }
}
#endif

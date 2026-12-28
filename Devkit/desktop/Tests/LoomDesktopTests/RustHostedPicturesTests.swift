#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RustHostedPicturesTests: DesktopStageTestCase {
    private static let size = CGSize(width: 120, height: 80)
    private static let rows = "ScrollView { VStack(spacing: 0) { for i in range(8) key i { Rect().fill(i % 2 == 0 ? \"#ff0000\" : tint).frame(width: 60, height: 30) } } }.frame(width: 60, height: 60)"

    override func setUp() {
        super.setUp()
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
    }

    private func view(_ body: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("state tint = \"#00ff00\"\nstate top = 0\nstate secret = false\n" + body), frame: CGRect(origin: .zero, size: Self.size), trust: .app)
        view.backgroundToken = "clear"
        return view
    }

    private func screen(_ view: LoomView) throws -> Screen { try XCTUnwrap(view.surface as? Screen) }

    private func pixels(_ image: LoomPixelImage?) -> [UInt8] { image?.pixels ?? [] }

    func testAPictureHoldsThePageInsideAsItIsShown() throws {
        func take(rust: Bool) throws -> [[UInt8]] {
            RustHostedPage.isOn = rust
            let host = try view("ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { Media(\"page\").frame(width: 100, height: 70) }.id(\"card\").frame(width: 110, height: 76, alignment: .topLeading).background(\"#0000ff\") }.frame(width: 120, height: 80, alignment: .topLeading)")
            let page = try view("ZStack(alignment: .topLeading) { \(Self.rows).margin(top: top) }.frame(width: 100, height: 70, alignment: .topLeading).background(\"#ffff00\")")
            let outer = try screen(host), inner = try screen(page)
            outer.embedded = { $0 == "page" ? inner : nil }
            var time = 0.0
            func draw() { time += 5; outer.frame(Self.size, scale: 1, time: time) }
            func pictures() throws -> [[UInt8]] {
                let card = try XCTUnwrap(host.element(id: "card"))
                let flying = try XCTUnwrap(FlightPicture.taken(of: card, in: outer))
                return [pixels(host.snapshotImage(scale: 1)), pixels(LoomElementBacking(card, in: host).picture(scale: 1))] + [try [10, 40, 60].flatMap { try picturePixel(flying, 20, $0) }]
            }
            draw()
            var all = try pictures()
            page.runtime.set("tint", .string("#ff00ff"))
            page.runtime.set("top", .int(10))
            draw()
            all += try pictures()
            _ = inner.scroll(CGPoint(x: 20, y: 40), dx: 0, dy: -45, precise: true)
            draw()
            all += try pictures()
            XCTAssertEqual(inner.drawsRustPage, rust, inner.hostedRefusal?.reason ?? inner.fallbackReason ?? "")
            return all
        }
        let swift = try take(rust: false), rust = try take(rust: true)
        XCTAssertEqual(Set(swift).count, swift.count)
        for (step, (a, b)) in zip(swift, rust).enumerated() { XCTAssertTrue(a == b, "picture \(step)") }
    }

    func testAPictureOfAScrolledPageShowsItsPlace() throws {
        func take(rust: Bool) throws -> [[UInt8]] {
            RustHostedPage.isOn = rust
            let host = try view("ZStack(alignment: .topLeading) { ZStack { \(Self.rows) }.id(\"card\").margin(top: top) }.frame(width: 120, height: 80, alignment: .topLeading)"), page = try screen(host)
            var all: [[UInt8]] = []
            page.frame(Self.size, scale: 1, time: 0)
            func add(_ time: Double) throws {
                page.frame(Self.size, scale: 1, time: time)
                all += [pixels(host.snapshotImage(scale: 1)), pixels(LoomElementBacking(try XCTUnwrap(host.element(id: "card")), in: host).picture(scale: 1))]
            }
            try add(5)
            _ = page.scroll(CGPoint(x: 20, y: 20), dx: 0, dy: -45, precise: true)
            try add(10)
            host.runtime.set("tint", .string("#ff00ff"))
            try add(15)
            XCTAssertEqual(page.drawsRustPage, rust, page.fallbackReason ?? "")
            return all
        }
        let swift = try take(rust: false), rust = try take(rust: true)
        XCTAssertEqual(Set(swift).count, swift.count)
        for (step, (a, b)) in zip(swift, rust).enumerated() { XCTAssertTrue(a == b, "picture \(step)") }
    }

    func testNoPictureIsTakenOnceThePageItselfOrOneInsideIsProtected() throws {
        let host = try view("Media(\"page\").fillWidth().fillHeight()"), page = try view("ZStack { Media(\"last\").fillWidth().fillHeight() }.fillWidth().fillHeight()")
        let last = try view("Rect().fill(tint).fillWidth().fillHeight().preventsCapture(secret)"), alone = try view("Rect().fill(tint).fillWidth().fillHeight().preventsCapture(secret)")
        let outer = try screen(host), inner = try screen(page), deepest = try screen(last), single = try screen(alone)
        outer.embedded = { $0 == "page" ? inner : nil }
        inner.embedded = { $0 == "last" ? deepest : nil }
        for (view, secret, drawn) in [(host, last, outer), (alone, alone, single)] {
            for (step, isSecret) in [false, true, false].enumerated() {
                secret.runtime.set("secret", .bool(isSecret))
                drawn.frame(Self.size, scale: 1, time: Double(step))
                XCTAssertEqual(view.snapshotImage(scale: 1) == nil, isSecret)
                XCTAssertEqual(FlightPicture.taken(of: view.runtime.root, in: drawn) == nil, isSecret)
            }
        }
    }
}
#endif

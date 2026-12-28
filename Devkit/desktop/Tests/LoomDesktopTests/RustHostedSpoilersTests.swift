#if DEBUG && (os(Linux) || os(Windows))
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedSpoilersTests: DesktopTextTestCase {
    private let window = TestRenderWindow()
    private let page = """
    state word = "MMMMMMMM"
    VStack(alignment: .leading, spacing: 0) {
        Text { Span(word).link("https://example.com").spoiler() }.font(size: 20).frame(width: 200, height: 40, alignment: .leading).onLink { emit("link", url) }
        for row in [1, 2, 3] key row {
            HStack(spacing: 0) { Text { Span("WWWW \\(row)").spoiler() }.font(size: 20) }.frame(width: 200, height: 40, alignment: .leading)
        }
        Spacer()
    }.fillWidth().fillHeight()
    """

    private func draw(inRust: @escaping (Double) -> Bool, _ steps: [(time: Double, act: (Screen) -> Void)]) throws -> Data {
        let wasOn = RustHostedPage.isOn
        defer { RustHostedPage.isOn = wasOn }
        let screen = try make(page)
        screen.clock.uptime = { [unowned self] in time }
        screen.painter.glass.keyWindow = { false }
        return try captureData(size, frame: { [unowned self] scale in
            RustHostedPage.isOn = inRust(time)
            window.perform { screen.frame(size, scale: scale, time: time) }
            XCTAssertEqual(screen.drawsRustPage, inRust(time))
        }) { [unowned self] index in
            guard index < steps.count else { return false }
            window.perform { steps[index].act(screen) }
            time = steps[index].time
            return true
        }
    }

    private func compare(_ steps: [(time: Double, act: (Screen) -> Void)], fromSwiftUntil handover: Double = 0, line: UInt = #line) throws {
        for count in 0 ... steps.count {
            let part = Array(steps.prefix(count)), at = part.last?.time ?? 0
            time = 0
            let swift = try draw(inRust: { _ in false }, part)
            time = 0
            XCTAssertEqual(try draw(inRust: { $0 >= handover }, part), swift, "at \(at) s", line: line)
        }
    }

    private func click(_ y: CGFloat, at now: Double) -> (Screen) -> Void {
        { [unowned self] in time = now; $0.click(CGPoint(x: y < 40 ? 30 : 100, y: y)) }
    }

    func testHiddenWordsFadeInAfterAClickAsInSwift() throws {
        try compare([(1, { _ in }), (10.05, click(20, at: 10)), (10.12, { _ in }), (10.5, { _ in }), (11, click(100, at: 10.8)), (12, { _ in })])
    }

    func testOtherWordsAreHiddenAgain() throws {
        try compare([(1.5, click(20, at: 1)), (2, { $0.runtime.set("word", .string("WWWW")) }), (3, { $0.runtime.set("word", .string("MMMMMMMM")) }), (4.5, click(20, at: 4))])
    }

    func testWordsUncoveredInSwiftStayUncoveredInRust() throws {
        try compare([(1.5, click(20, at: 1)), (2, click(60, at: 1.9)), (3, { _ in }), (4.5, click(100, at: 4))], fromSwiftUntil: 3)
    }

    func testALinkInHiddenWordsOpensWithTheSecondClick() throws {
        for inRust in [false, true] {
            var links: [String] = []
            time = 0
            _ = try draw(inRust: { _ in inRust }, [(1, { $0.hear { name, _ in links.append(name) } }), (2.5, click(20, at: 2)), (3, { XCTAssertEqual(links, []); $0.click(CGPoint(x: 30, y: 20)) })])
            XCTAssertEqual(links, ["link"], "\(inRust)")
        }
    }
}
#endif

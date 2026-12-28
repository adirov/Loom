@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TouchpadFlickTests: ScreenTestCase {
    private let point = CGPoint(x: 200, y: 360)
    private let window = CGSize(width: 400, height: 720)
    private var now = 0.0
    private var usual = false

    override func setUp() {
        usual = Screen.endsScrollAtRest
        Screen.endsScrollAtRest = false
    }

    override func tearDown() { Screen.endsScrollAtRest = usual }

    private func chat(scale: CGFloat) throws -> Screen {
        let screen = try make("""
        ScrollView(anchor: .bottom) { List(spacing: 0) { for row in range(300) key row { Rect().frame(width: 400, height: 60) } } }.id("list").frame(width: 400, height: 720)
        """, size: window)
        now = 0
        screen.clock.uptime = { [unowned self] in self.now }
        scaleOfFrames = scale
        frame(screen, after: 0)
        return screen
    }

    private var scaleOfFrames: CGFloat = 1

    private func frame(_ screen: Screen, after seconds: Double) {
        now += seconds
        screen.frame(window, scale: scaleOfFrames, time: now)
    }

    private func list(_ screen: Screen) throws -> Element { try XCTUnwrap(find(screen, "list")) }

    private func flick(_ screen: Screen, total: Double, toward sign: Double, rate: Double = 120, lifts: Bool) throws -> (most: CGFloat, after: CGFloat) {
        let e = try list(screen)
        let count = Int(rate * 0.6), weights = (0..<count).map { exp(-Double($0) / (rate * 0.12)) }
        let sum = weights.reduce(0, +)
        var most: CGFloat = 0
        for weight in weights {
            now += 1 / rate
            screen.scroll(point, dx: 0, dy: sign * total * weight / sum, precise: true)
            frame(screen, after: 0)
            most = max(most, abs(e.overscrollY))
        }
        if lifts { _ = screen.lift() }
        var after: CGFloat = 0
        for _ in 0..<30 {
            frame(screen, after: 1.0 / 60)
            after = max(after, abs(e.overscrollY))
        }
        return (most, after)
    }

#if os(Linux) || os(Windows)
    func testAFlickAtTheEndOfAChatStaysInTheBand() throws {
        for (total, scale, lifts) in [(1200.0, 1.0, false), (2500, 1, false), (2500, 2, false), (2500, 2, true)] {
            let screen = try chat(scale: scale)
            screen.scroll(point, dx: 0, dy: -1_000_000, precise: false)
            frame(screen, after: 0.1)
            let e = try list(screen)
            XCTAssertEqual(e.scrollOffset.y, e.maxScrollOffset, accuracy: 0.5)
            let (most, _) = try flick(screen, total: total, toward: -1, lifts: lifts)
            let band = 720 * 0.075 * total / (720 + 0.075 * total)
            XCTAssertLessThanOrEqual(most, CGFloat(band) * 1.5, "total \(total) scale \(scale) lifts \(lifts): most \(most), band \(band)")
        }
    }
#endif

    func testAFlickAtTheStartOfAChatStaysInTheBand() throws {
        for (total, scale) in [(1200.0, 1.0), (2500, 2)] {
            let screen = try chat(scale: scale)
            screen.scroll(point, dx: 0, dy: 1_000_000, precise: false)
            frame(screen, after: 0.1)
            let e = try list(screen)
            XCTAssertEqual(e.scrollOffset.y, 0, accuracy: 0.5)
            let (most, _) = try flick(screen, total: total, toward: 1, lifts: false)
            let band = 720 * 0.075 * total / (720 + 0.075 * total)
            XCTAssertLessThanOrEqual(most, CGFloat(band) * 1.5, "total \(total) scale \(scale): most \(most), band \(band)")
        }
    }
}

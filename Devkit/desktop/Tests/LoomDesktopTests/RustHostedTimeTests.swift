#if DEBUG && (os(Linux) || os(Windows))
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedTimeTests: DesktopTextTestCase {
    private var reference = HostedFrames()
    private let window = TestRenderWindow()
    private let dims = CGPoint(x: 20, y: 20), shrinks = CGPoint(x: 20, y: 60)
    private let page = """
    VStack(spacing: 0) {
        Rect().fill(.red).frame(width: 200, height: 40).onTap {}
        Rect().fill(.blue).frame(width: 200, height: 40).pressScale(0.5).pressOpacity(1).onTap {}
        Spacer()
    }.fillWidth().fillHeight()
    """

    private func draw(inRust: Bool, _ steps: [(time: Double, act: (Screen) -> Void)]) throws -> Data {
        if !inRust && RustHostedPage.rustOnly {
            time = steps.last?.time ?? time
            return try reference.next(name).picture
        }
        hold(RustHostedPage.isOn, inRust) { RustHostedPage.isOn = $0 }
        let screen = try make(page)
        screen.clock.uptime = { [unowned self] in time }
        return try captureData(size, frame: { [unowned self] scale in
            window.perform { screen.frame(size, scale: scale, time: time) }
            XCTAssertEqual(screen.drawsRustPage, inRust)
        }) { [unowned self] index in
            guard index < steps.count else { return false }
            window.perform { steps[index].act(screen) }
            time = steps[index].time
            return true
        }
    }

    private func compare(_ steps: [(time: Double, act: (Screen) -> Void)], moves: [Bool], line: UInt = #line) throws {
        let plain = try draw(inRust: false, [])
        for index in steps.indices {
            let part = Array(steps.prefix(index + 1)), swift = try draw(inRust: false, part)
            XCTAssertEqual(swift != plain, moves[index], "Swift at \(steps[index].time) s", line: line)
            XCTAssertEqual(try draw(inRust: true, part), swift, "at \(steps[index].time) s", line: line)
        }
    }

    private func press(_ p: CGPoint, at now: Double) -> (Screen) -> Void { { [unowned self] in time = now; $0.down(p, button: 0, clicks: 1, modifiers: 0) } }

    private func lift(_ p: CGPoint, at now: Double) -> (Screen) -> Void { { [unowned self] in time = now; $0.up(p, button: 0, clicks: 1, modifiers: 0) } }

    func testAPressAfterARestShrinksFromTheMomentItHappens() throws {
        try compare([(1, { _ in }), (10.02, press(shrinks, at: 10)), (10.06, { _ in }), (12, { _ in }), (20.02, lift(shrinks, at: 20)), (20.06, { _ in }), (22, { _ in })],
                    moves: [false, true, true, true, true, true, false])
    }

    func testAClickBetweenTwoPicturesLooksAsInSwift() throws {
        for (p, shows) in [(dims, false), (shrinks, true)] {
            let click: (Screen) -> Void = { [unowned self] in press(p, at: 1.001)($0); lift(p, at: 1.04)($0) }
            try compare([(1, { _ in }), (1.05, click), (1.08, { _ in }), (3, { _ in })], moves: [false, shows, shows, false])
        }
    }

    func testInputsKeepTheirOrderAndNeverComeBeforeTheLastPicture() throws {
        var times: [Double] = []
        let note: (Screen) -> Void = { times.append($0.hostedPage?.now ?? -1) }
        _ = try draw(inRust: true, [(1, { _ in }), (1.05, { [unowned self] in
            note($0)
            press(shrinks, at: 1)($0)
            note($0)
            time = 1.02
            $0.move(shrinks, held: true)
            note($0)
            lift(shrinks, at: 1.04)($0)
            note($0)
        }), (1.1, note)])
        XCTAssertEqual(times, [1, 1, 1.02, 1.04, 1.05])
    }
}
#endif

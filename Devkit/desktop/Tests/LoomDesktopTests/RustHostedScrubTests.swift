#if os(Linux) || os(Windows)
import LoomCore
@testable import LoomRenderer
import XCTest

final class RustHostedScrubTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 80) }

    private func compare(_ source: String, _ act: (Screen) -> Void) throws -> [String] {
        let wasOn = RustHostedPage.isOn
        defer { RustHostedPage.isOn = wasOn }
        func answers(rust: Bool) throws -> [String] {
            RustHostedPage.isOn = rust
            let screen = try open(source, held: true)
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            var heard: [String] = []
            screen.hear { name, args in
                heard.append(([name] + args.map { $0 == .null ? "null" : $0.text }).joined(separator: " "))
            }
            act(screen)
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            return heard
        }
        let rust = try answers(rust: true)
        if !RustHostedPage.rustOnly { XCTAssertEqual(try answers(rust: false), rust) }
        return rust
    }

    private let progress = """
    Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": false, "scrubUsesControlWidth": true])
        .padding(h: 20).frame(width: 200, height: 40)
        .onScrub { emit("progress", phase, value) }
        .onChange { emit("seek", newValue) }
    """

    func testAPlaybackPreviewFollowsThePointerAndLeavesOnce() throws {
        for tip in ["", ".tooltip(\"Play\")"] {
            let heard = try compare("""
            VStack(spacing: 0) {
                \(progress)
                Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": true])
                    .frame(width: 200, height: 40).onScrub { emit("volume", phase, value) }.onChange {}\(tip)
            }
            """) { screen in
                screen.move(CGPoint(x: 50, y: 20), held: false)
                screen.move(CGPoint(x: 50, y: 30), held: false)
                screen.move(CGPoint(x: 100, y: 20), held: false)
                screen.hoverAfterScroll(CGPoint(x: 150, y: 20))
                screen.move(CGPoint(x: 150, y: 60), held: false)
                screen.exit()
                screen.exit()
            }
            XCTAssertEqual(heard, ["progress hover 25", "progress hover 50", "progress hover 75",
                                   "progress hover null", "volume hover 75", "volume hover null"], tip)
        }
    }

    func testPressWithOrWithoutAPriorMoveKeepsThePreviewThroughAnOutsideDrag() throws {
        for moved in [false, true] {
            let heard = try compare("""
            VStack(spacing: 0) {
                \(progress)
                Rect().frame(width: 200, height: 40).tooltip("Play")
            }
            """) { screen in
                let start = CGPoint(x: 50, y: 20), end = CGPoint(x: 140, y: 120)
                if moved { screen.move(start, held: false) }
                screen.down(start, button: 0, clicks: 1, modifiers: 0)
                screen.move(CGPoint(x: 100, y: 20), held: true)
                screen.move(end, held: true)
                screen.up(end, button: 0, clicks: 1, modifiers: 0)
                screen.exit()
            }
            XCTAssertEqual(heard, ["progress hover 25", "progress start null", "progress move null",
                                   "progress hover 50", "progress move 50", "progress hover 70", "progress move 70",
                                   "progress end null", "seek 75", "progress move null", "progress hover null"])
        }
    }

    func testCancellingADragStillLetsThePointerLeaveWithoutSeeking() throws {
        let heard = try compare("""
        VStack(spacing: 0) {
            \(progress)
            Rect().frame(width: 200, height: 40)
        }
        """) { screen in
            screen.down(CGPoint(x: 50, y: 20), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: 100, y: 20), held: true)
            screen.settlePress()
            screen.exit()
        }
        XCTAssertEqual(heard, ["progress hover 25", "progress start null", "progress move null",
                               "progress hover 50", "progress move 50", "progress end null", "progress hover null"])
    }
}
#endif

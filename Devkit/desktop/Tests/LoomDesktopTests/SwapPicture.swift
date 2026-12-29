@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

enum SwapPicture {
    static let size = CGSize(width: 120, height: 80)

    static func art(_ name: String, _ canvas: Canvas, _ rect: CGRect) -> Bool {
        canvas.fill(rect.insetBy(dx: name == "old" ? 0 : 10, dy: 0), Radii(), name == "old" ? Ink(0, 0, 1, 1) : Ink(1, 0, 0, 0.5))
        return true
    }

    static func taken(of view: String, _ steps: Options.Step...) throws -> TestPNG.Picture {
        let screen = try Screen(document: LoomCompiler.compile("state on = false\non turn() { on = true }\nZStack { \(view) }.fillWidth().fillHeight().background(\"#ffffff\")"), title: "", size: size, state: [:])
        screen.images.wear(icons: nil, pictures: { name in
            guard name == "old" || name == "new" else { return nil }
            let pixels: [UInt8] = (0..<1600).flatMap { name == "old" ? [255, 0, 0, 255] : (10..<30).contains($0 % 40) ? [0, 0, 128, 128] : [0, 0, 0, 0] }
            return (pixels, 40, 1)
        })
        Desktop.draw = { screen.frame(size, scale: $0, time: Desktop.ahead) }
        defer { Desktop.draw = nil }
        return try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--scale", "1"], steps: steps)))
    }

    static func taken(of view: String, during transition: LoomContentTransition, at progress: Double) throws -> TestPNG.Picture {
        var (early, late) = (0.0, transition.duration)
        for _ in 0..<50 {
            let middle = (early + late) / 2
            if transition.progress(at: middle) < progress { early = middle } else { late = middle }
        }
        return try taken(of: view, .handle("turn", []), .wait(late))
    }

    static func still(_ view: String, on: Bool, _ pose: LoomSwapMove.Pose) -> String {
        "ZStack { \(view.replacingOccurrences(of: #"\bon\b"#, with: "\(on)", options: .regularExpression)) }.offset(x: \(pose.x), y: \(pose.y)).opacity(\(pose.opacity))"
    }

    static func furthest(_ one: TestPNG.Picture, _ other: TestPNG.Picture) -> Int {
        guard one.width == other.width, one.height == other.height else { return .max }
        return zip(one.rgba, other.rgba).lazy.map { abs(Int($0) - Int($1)) }.max() ?? 0
    }

    static func assertMixes(_ view: String, _ transition: LoomContentTransition, line: UInt = #line) throws {
        let old = try taken(of: view), new = try taken(of: view, .handle("turn", []), .wait(transition.duration + 1))
        XCTAssertGreaterThan(furthest(old, new), 40, view, line: line)
        for progress in [0, 0.25, 0.75] {
            let mixed = zip(old.rgba, new.rgba).map { UInt8((Double($0) * (1 - progress) + Double($1) * progress).rounded()) }
            let shown = try taken(of: view, during: transition, at: progress)
            XCTAssertLessThanOrEqual(furthest(shown, TestPNG.Picture(width: old.width, height: old.height, rgba: mixed)), 2, "\(progress) \(view)", line: line)
        }
    }

    static func assertMoves(_ view: String, _ transition: LoomContentTransition, by size: CGSize, at progress: Double, line: UInt = #line) throws {
        let poses = transition.move.poses(at: progress, across: size), plain = view.replacingOccurrences(of: #"\.contentTransition\("\w+"\)"#, with: "", options: .regularExpression)
        let old = still(plain, on: false, poses.old), new = still(plain, on: true, poses.new)
        var pictures = [new, old]
        if case .moveIn = transition.move { pictures.reverse() }
        let shown = try taken(of: view, during: transition, at: progress), expected = try taken(of: "Group { \(pictures.joined(separator: " ")) }")
        XCTAssertLessThanOrEqual(furthest(shown, expected), 2, "\(progress) \(view)", line: line)
    }
}

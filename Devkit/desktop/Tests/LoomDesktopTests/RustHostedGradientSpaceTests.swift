#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedGradientSpaceTests: DesktopStageTestCase {
    private let size = CGSize(width: 120, height: 100)
    private typealias Step = (LoomView) -> Void
    private typealias Shot = (pixels: [UInt8], samples: [CGFloat])
    private var samples: [CGFloat] = []

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
    }

    private func ramp(_ y: CGFloat) -> LoomColor {
        samples.append(y)
        return .loomSRGB(red: y / 160, green: y < 35 ? 0 : 1, blue: 0.5, alpha: 1)
    }

    private func shots(_ body: String, _ steps: [Step], rust: Bool) throws -> [Shot] {
        RustHostedPage.isOn = rust
        let document = try LoomCompiler.compile("""
        state taller = false
        ZStack(alignment: .topLeading) { \(body) }.fillWidth().fillHeight().background("#ffffff")
        """)
        let view = LoomView(document: document, frame: CGRect(origin: .zero, size: size), trust: .app)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 0 }
        return try steps.enumerated().map { index, step in
            samples = []
            step(view)
            let picture = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: Double(index + 1)) })
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            let pixels = try capturedPixels(picture, byteCount: Int(size.width * size.height) * 4) { read in
                _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
            }
            return (pixels, samples.sorted())
        }
    }

    private func compare(_ body: String, _ steps: [Step], width: Int? = nil, line: UInt = #line) throws -> [Shot] {
        let swift = try shots(body, steps, rust: false), rust = try shots(body, steps, rust: true)
        for (index, pair) in zip(swift, rust).enumerated() {
            XCTAssertEqual(pair.0.samples, pair.1.samples, "samples at step \(index)", line: line)
            let across = Int(size.width), shown = width ?? across
            let most = zip(pair.0.pixels, pair.1.pixels).enumerated().map { $0.offset / 4 % across < shown ? abs(Int($0.element.0) - Int($0.element.1)) : 0 }.max() ?? 255
            XCTAssertLessThanOrEqual(most, 3, "picture at step \(index)", line: line)
        }
        return swift
    }

    func testTheCardAndItsButtonFollowOneSpaceUntilTheAppRemovesIt() throws {
        let pictures = try compare("""
        VStack(spacing: 0) {
            Rect().fill("#222222").frame(width: 80, height: 12)
            Rect().fill("#ff0000").gradient(space: "card", samples: 4).frame(width: 80, height: 30)
            Rect().gradient(space: "card", samples: 8, sampleAt: 5.5).frame(width: 80, height: 18)
        }
        """, [
            { _ in },
            { $0.setGradientSpace("card", offset: 2.25, color: self.ramp) },
            { $0.setGradientSpaceOffset("card", 2.25) },
            { $0.setGradientSpaceOffset("card", 22.25) },
            { $0.removeGradientSpace("card") }
        ])
        XCTAssertEqual(pictures[1].samples, [14.25, 24.25, 34.25, 44.25, 49.75])
        XCTAssertEqual(pictures[2].samples, [])
        XCTAssertEqual(pictures[3].samples, [34.25, 44.25, 54.25, 64.25, 69.75])
        XCTAssertFalse(pictures[0].pixels == pictures[1].pixels)
        XCTAssertTrue(pictures[1].pixels == pictures[2].pixels)
        XCTAssertFalse(pictures[1].pixels == pictures[3].pixels)
        XCTAssertTrue(pictures[0].pixels == pictures[4].pixels)
    }

    func testRowsResampleWhenLaidOutAndOnlyTheReplacedSpaceChangesColor() throws {
        let pictures = try compare("""
        VStack(spacing: 0) {
            Rect().gradient(space: "first", samples: 3).frame(width: 80, height: taller ? 40 : 20)
            Rect().gradient(space: "second", samples: 2).frame(width: 80, height: 24).offset(y: 3)
        }.offset(y: 4)
        """, [
            {
                $0.setGradientSpace("first", offset: 1, color: self.ramp)
                $0.setGradientSpace("second", offset: 10, color: self.ramp)
            },
            {
                $0.runtime.set("taller", .bool(true))
                $0.setGradientSpaceOffset("second", 14)
            },
            { view in
                view.setGradientSpace("first", offset: 1) { y in
                    self.samples.append(y)
                    return .loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
                }
            },
            { $0.removeGradientSpace("first") },
            { $0.setGradientSpace("first", offset: 1, color: self.ramp) },
            {
                $0.runtime.set("taller", .bool(false))
                $0.setGradientSpaceOffset("second", 34)
            }
        ])
        XCTAssertEqual(pictures[0].samples, [5, 15, 25, 37, 61])
        XCTAssertEqual(pictures[1].samples, [5, 25, 45, 61, 85])
        XCTAssertEqual(pictures[2].samples, [5, 25, 45])
        XCTAssertEqual(pictures[3].samples, [])
        XCTAssertEqual(pictures[4].samples, [5, 25, 45])
        XCTAssertEqual(pictures[5].samples, [5, 15, 25])
        XCTAssertFalse(pictures[1].pixels == pictures[2].pixels)
        XCTAssertFalse(pictures[2].pixels == pictures[3].pixels)
        XCTAssertTrue(pictures[1].pixels == pictures[4].pixels)
    }

    func testTheRowCarriesItsColorsUntilTheAppMovesTheSpace() throws {
        let pictures = try compare("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill("clear").frame(width: 80, height: 24)
                Rect().gradient(space: "row", samples: 3).frame(width: 80, height: 32)
                Rect().fill("clear").frame(width: 80, height: 160)
            }
        }.frame(width: 100, height: 90).id("list")
        """, [
            { $0.setGradientSpace("row", offset: 2, color: self.ramp) },
            { view in
                guard let list = view.element(id: "list") else { return XCTFail("missing list") }
                view.scroll(list, by: 12)
            },
            { $0.setGradientSpaceOffset("row", 32) }
        ], width: 90)
        XCTAssertEqual(pictures[0].samples, [26, 42, 58])
        XCTAssertEqual(pictures[1].samples, [])
        XCTAssertEqual(pictures[2].samples, [44, 60, 76])
        XCTAssertFalse(pictures[0].pixels == pictures[1].pixels)
        XCTAssertFalse(pictures[1].pixels == pictures[2].pixels)
    }
}
#endif

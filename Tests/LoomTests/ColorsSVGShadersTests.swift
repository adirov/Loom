import Foundation
@testable import LoomCompiler
@testable import LoomCore
import XCTest

final class ColorsSVGShadersTests: XCTestCase {
    private final class Sink: LoomPathSink {
        var verbs: [String] = []
        var last = CGPoint.zero
        func pathMove(_ point: CGPoint) { verbs.append("M"); last = point }
        func pathLine(_ point: CGPoint) { verbs.append("L"); last = point }
        func pathCurve(_ point: CGPoint, control1: CGPoint, control2: CGPoint) { verbs.append("C"); last = point }
        func pathQuad(_ point: CGPoint, control: CGPoint) { verbs.append("Q"); last = point }
        func pathClose() { verbs.append("Z") }
    }

    func testAnArcWithARadiusTooSmallToSquareIsALine() {
        for radii in ["1e-154 1e-154", "1e-200 1e-200", "1e-200 5", "5 1e-200"] {
            let sink = Sink()
            XCTAssertTrue(LoomPathData.parse("M0 0 A\(radii) 0 0 1 10 10", into: sink), radii)
            XCTAssertEqual(sink.verbs, ["M", "L"], radii)
            XCTAssertEqual(sink.last, CGPoint(x: 10, y: 10), radii)
        }
        let round = Sink()
        XCTAssertTrue(LoomPathData.parse("M0 0 A10 10 0 0 1 10 10", into: round))
        XCTAssertEqual(round.verbs, ["M", "C"])
    }

    func testEmitArcReportsContinuationsAndDegenerateInputs() {
        func segments(_ from: (Double, Double), _ radii: (Double, Double), _ rotation: Double, _ large: Bool, _ sweep: Bool, _ to: (Double, Double)) -> [LoomPathData.ArcSegment] {
            var out: [LoomPathData.ArcSegment] = []
            LoomPathData.emitArc(from: from, radii: radii, rotation: rotation, large: large, sweep: sweep, to: to) { out.append($0) }
            return out
        }
        func continuations(_ list: [LoomPathData.ArcSegment]) -> [Bool] {
            list.compactMap { if case let .cubic(_, _, _, _, _, _, c) = $0 { return c }; return nil }
        }
        XCTAssertTrue(segments((5, 5), (10, 10), 0, false, true, (5, 5)).isEmpty)
        for bad in [((0.0, 5.0), 0.0), ((10.0, 10.0), Double.nan), ((10.0, 10.0), Double.infinity)] {
            let line = segments((0, 0), bad.0, bad.1, false, true, (8, 9))
            XCTAssertEqual(line.count, 1)
            guard case .line(8, 9) = line[0] else { return XCTFail("expected line for \(bad)") }
        }
        let half = segments((0, 0), (10, 10), 0, false, true, (20, 0))
        XCTAssertEqual(continuations(half), [true, false])
        guard case .cubic(_, _, _, _, 20, 0, false) = half[1] else { return XCTFail("expected exact endpoint") }
        XCTAssertEqual(continuations(segments((0, 0), (10, 10), 0, true, true, (10, 10))), [true, true, false])
        XCTAssertEqual(continuations(segments((0, 0), (10, 10), 30, true, true, (0.1, 0))), [true, true, true, false])
        XCTAssertEqual(continuations(segments((0, 0), (2, 1), 45, false, false, (20, 10))), [true, false])
    }

    func testABorderWithAColourAndNoWidthIsOnePointWide() throws {
        func width(_ modifiers: String) throws -> CGFloat {
            let document = try LoomCompiler.compile("Rect()\(modifiers).frame(width: 40, height: 40)", trust: .app)
            return LoomTestPage(document: document, trust: .app).root.style.borderWidth
        }
        XCTAssertEqual(try width(".border()"), 1)
        XCTAssertEqual(try width(".border(.red)"), 1)
        XCTAssertEqual(try width(".border(color: .red)"), 1)
        XCTAssertEqual(try width(".border(.red, opacity: 0.5)"), 1)
        XCTAssertEqual(try width(".border(.red, dash: [4, 2])"), 1)
        XCTAssertEqual(try width(".border(light: .red, dark: .blue)"), 1)
        XCTAssertEqual(try width(".border(.red, 3)"), 3)
        XCTAssertEqual(try width(".border(.red, width: 3)"), 3)
        XCTAssertEqual(try width(".border(.red, 0)"), 0)
        XCTAssertEqual(try width(".borderWidth(2).border(.red)"), 2)
        XCTAssertEqual(try width(".border(.red).borderWidth(2)"), 2)
        XCTAssertEqual(try width(".border(.red, leading: 4)"), 0)
        XCTAssertEqual(try width(".border(leading: 4).border(.red)"), 0)
    }

    func testColoursFromMetaTokensAreKnownToTheThemeLint() throws {
        let theme = LoomThemeVocabulary(colors: ["accent", "background", "card", "secondary", "text", "clear"], fonts: ["body"])
        func messages(_ source: String) throws -> [String] {
            var found: [String] = []
            _ = try LoomCompiler.compile(source, trust: .app, theme: theme) { found.append($0.message) }
            return found
        }
        XCTAssertEqual(try messages("""
        meta tokens = ["listGray": "secondary", "highlight": "background@0.25"]
        Text("Archive").color(.listGray).background(.highlight)
        """), [])
        XCTAssertEqual(try messages("""
        meta tokensState = "palette"
        state palette = ["listGray": "secondary"]
        Text("Archive").color(.listGray)
        """), [])
        let unknown = try messages("""
        meta tokens = ["listGray": "secondary"]
        Text("Archive").color(.listGrey)
        """)
        XCTAssertEqual(unknown.count, 1)
        XCTAssertTrue(unknown.first?.hasPrefix("unknown colour token .listGrey") == true)
    }
}

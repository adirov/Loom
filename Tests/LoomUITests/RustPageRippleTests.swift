#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RustPageRippleTests: RustPageTestCase {
    func testSegmentsAreMirroredAndClickedRightToLeftOnARustPage() throws {
        LoomView.setInterfaceRightToLeft(true); defer { LoomView.setInterfaceRightToLeft(false) }
        let points = stride(from: 30, to: 270, by: 4).flatMap { x in stride(from: 104, to: 136, by: 3).map { CGPoint(x: x, y: $0) } }
        try compareDrawing(#"state t = 0\#nVStack { Segments(titles: ["Media", "Old files"], binding: $t).frame(width: 240, height: 34) }"#, size: CGSize(width: 300, height: 240), at: points) { hand in
            for (x, index) in [(90, 1), (210, 0)] {
                try hand.send(.leftMouseDown, CGFloat(x), 120); try hand.send(.leftMouseUp, CGFloat(x), 120)
                XCTAssertEqual(hand.view.runtime.value(of: "t"), .int(index))
                try hand.look("chose \(index)", after: 2)
            }
        }
    }

    func testARippleGrowsAndFadesTheSameInBothEngines() throws {
        let rows = [
            ("menu row", ".frame(height: 40).fillWidth().hoverColor(\"#f1f1f1\").ripple(\"#c8c8c8\")", CGPoint(x: 60, y: 20)),
            ("round button", ".frame(width: 200, height: 40).background(\"#3390ec\").cornerRadius(20).ripple(\"#1f6fc0\")", CGPoint(x: 100, y: 12)),
            ("bubble", ".frame(width: 200, height: 40).background(\"#e0ffd0\").cornerRadius(topLeading: 4, topTrailing: 18, bottomTrailing: 10, bottomLeading: 0).ripple(\"#80c060\")", CGPoint(x: 196, y: 37)),
        ]
        let size = CGSize(width: 240, height: 120), moments = [0.03, 0.05, 0.08, 0.14, 0.4]
        let points = stride(from: 2, to: 240, by: 6).flatMap { x in stride(from: 2, to: 120, by: 6).map { CGPoint(x: x, y: $0) } }
        for (name, look, press) in rows {
            let source = """
            state taps = 0
            ScrollView { VStack(alignment: "leading", spacing: 0) {
                Rect().frame(height: 30).fillWidth().background("#ffffff")
                HStack { Rect().frame(width: 24, height: 24).background("#404040").cornerRadius(12); Spacer() }.padding(horizontal: 20)\(look).onTap { taps += 1 }.id("row")
            } }.background("#ffffff")
            """
            let seen = try compareDrawing(source, size: size, at: points, tolerance: 12, spare: 4) { hand in
                let frame = try hand.frame("row"), x = frame.minX + press.x, y = frame.minY + press.y
                try hand.send(.mouseMoved, x, y)
                try hand.look("\(name) over")
                hand.stopTime()
                try hand.send(.leftMouseDown, x, y)
                hand.showFrame()
                for (at, moment) in moments.enumerated() {
                    hand.passTime(moment)
                    try hand.look("\(name) wave \(at)", after: 0.02)
                }
                try hand.send(.leftMouseUp, x, y)
                for at in 0 ..< 3 {
                    hand.passTime(0.06)
                    try hand.look("\(name) fading \(at)", after: 0.02)
                }
                hand.passTime(0.5)
                try hand.look("\(name) gone")
            }
            XCTAssertEqual(Set(moments.indices.map { seen["\(name) wave \($0)"] }).count, moments.count, "\(name): the wave stands still")
            XCTAssertNotEqual(seen["\(name) fading 1"], seen["\(name) fading 0"])
            XCTAssertEqual(seen["\(name) gone"], seen["\(name) over"])
        }
    }

    func testAPageChangeDoesNotStopTheRipple() throws {
        let source = """
        state count = 0
        VStack(alignment: "leading", spacing: 0) {
            HStack { Rect().frame(width: 24 + count, height: 24).background("#404040"); Spacer() }.frame(height: 60).fillWidth().ripple("#80a0ff").onTap { count += 0 }.id("row")
        }.fillHeight().background("#ffffff")
        """
        let points = stride(from: 3, to: 240, by: 12).flatMap { x in [4, 30, 55].map { CGPoint(x: x, y: $0) } }
        let seen = try compareDrawing(source, size: CGSize(width: 240, height: 60), at: points, tolerance: 12, spare: 2) { hand in
            hand.stopTime()
            try hand.send(.leftMouseDown, 120, 30)
            hand.showFrame()
            hand.passTime(0.05)
            try hand.look("small", after: 0.02)
            set(hand.view, "count", .int(60))
            hand.passTime(0.05)
            try hand.look("changed", after: 0.02)
            hand.passTime(0.6)
            try hand.look("full", after: 0.02)
        }
        XCTAssertNotEqual(seen["changed"], seen["small"])
        XCTAssertNotEqual(seen["full"], seen["changed"])
    }
}
#endif

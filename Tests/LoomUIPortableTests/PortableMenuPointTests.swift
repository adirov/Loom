import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PortableMenuPointTests: XCTestCase {
    private struct Host: LoomMenuPointHost {
        func absoluteFrame(_ e: Element) -> CGRect {
            CGRect(x: 80, y: 30, width: 60, height: 20)
        }

        func menuSegments(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])? {
            (point.x - 100, [
                CGRect(x: 10, y: 0, width: 10, height: 10),
                CGRect(x: 20, y: 0, width: 10, height: 10),
            ])
        }

        func tapModifiers(onPress: Bool) -> Value {
            .list([.string(onPress ? "option" : "shift")])
        }
    }

    private func element(_ source: String) throws -> Element {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        return try XCTUnwrap(runtime.root)
    }

    func testMenuUsesLocalAndRootCoordinates() throws {
        let rect = try element("Rect()")
        let host = Host()
        let local = CGPoint(x: 32, y: 7)
        let root = CGPoint(x: 112, y: 37)

        XCTAssertEqual(host.menuPoint(rect, at: local), root)
        XCTAssertEqual(host.menuPoint(rect, at: nil), CGPoint(x: 110, y: 40))
        XCTAssertEqual(host.menuPointArguments(rect, at: root), [.double(32), .double(7), .double(112), .double(37), .int(-1)])
    }

    func testMenuSegmentUsesHalfOpenLayerCoordinates() throws {
        let segments = try element(#"Segments(titles: ["A", "B"], selected: 0)"#)
        let host = Host()
        let cases: [(x: CGFloat, segment: Int)] = [(109, -1), (110, 0), (119, 0), (120, 1), (129, 1), (130, -1)]

        for (x, segment) in cases {
            XCTAssertEqual(host.menuPointArguments(segments, at: CGPoint(x: x, y: 45)).last, .int(segment), "root x = \(x)")
        }
    }

    func testTapPointUsesActivationOrPressModifiers() throws {
        let host = Host()
        let local = CGPoint(x: 8, y: 3)
        let plain = try element("state hit = 0\nRect().onTap { hit = 1 }")
        let activation = try element("state hit = 0\nRect().onTap { hit = x }")
        let press = try element("state hit = 0\nRect().tapOnPress().onTap { hit = x }")

        XCTAssertEqual(host.tapPointArguments(plain, local), [])
        XCTAssertEqual(host.tapPointArguments(activation, local), [.double(8), .double(3), .double(88), .double(33), .list([.string("shift")])])
        XCTAssertEqual(host.tapPointArguments(press, nil), [.double(30), .double(10), .double(110), .double(40), .list([.string("option")])])
    }
}

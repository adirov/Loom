#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

class RustPageTestCase: VisibleWindowTestCase {
    final class Hand {
        let view: LoomView
        fileprivate let points: [CGPoint]
        fileprivate(set) var seen: [(step: String, colors: [[Int]])] = []
        fileprivate var isDown = false

        fileprivate init(_ view: LoomView, _ points: [CGPoint]) { (self.view, self.points) = (view, points) }

        func frame(_ id: String) throws -> CGRect { view.absoluteFrame(try XCTUnwrap(view.element(id: id))) }

        func send(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat) throws {
            let window = try XCTUnwrap(view.window)
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: x, y: y), to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                                         context: nil, eventNumber: 0, clickCount: type == .mouseMoved ? 0 : 1, pressure: type == .leftMouseDown || type == .leftMouseDragged ? 1 : 0))
            isDown = type == .leftMouseDown || isDown && type != .leftMouseUp
            switch type {
            case .leftMouseDown: view.mouseDown(with: event)
            case .leftMouseUp: view.mouseUp(with: event)
            case .leftMouseDragged: view.mouseDragged(with: event)
            default: view.mouseMoved(with: event)
            }
            CATransaction.flush()
        }

        func stopTime() {
            view.layer?.speed = 0
            view.layer?.timeOffset = 100
        }

        func passTime(_ seconds: Double) { view.layer?.timeOffset += seconds }

        func look(_ step: String, after seconds: Double = 0.45) throws {
            RunLoop.main.run(until: Date().addingTimeInterval(seconds))
            let image = try coreAnimationImage(of: XCTUnwrap(view.layer))
            seen.append((step, try points.map { point in
                let color = try XCTUnwrap(image.colorAt(x: Int(point.x), y: Int(point.y))?.usingColorSpace(.sRGB))
                return [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
            }))
        }
    }

    @discardableResult
    func playInBothEngines(_ source: String, size: CGSize, state: [String: Value] = [:], at points: [CGPoint], tolerance: Int = 6, spare: Int = 0, _ play: (Hand) throws -> Void) throws -> [String: [[Int]]] {
        let wasOn = LoomRustPage.isOn, button = LoomView.primaryButtonDown, old = getenv("TG_RUST_UI").map { String(cString: $0) }
        defer {
            LoomRustPage.isOn = wasOn
            LoomView.primaryButtonDown = button
            if let old { setenv("TG_RUST_UI", old, 1) } else { unsetenv("TG_RUST_UI") }
        }
        let hands = try [false, true].map { isRust in
            LoomRustPage.isOn = isRust
            setenv("TG_RUST_UI", isRust ? "1" : "0", 1)
            let view = try loomView(source, width: size.width, height: size.height, state: state, trust: .app, encoded: true)
            let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = view
            window.orderFrontRegardless()
            defer {
                window.contentView = nil
                window.close()
            }
            view.updateNow()
            let hand = Hand(view, points)
            LoomView.primaryButtonDown = { hand.isDown }
            try hand.look("open", after: 0.2)
            XCTAssertEqual(view.rustPage?.isLive == true, isRust)
            try play(hand)
            XCTAssertEqual(view.rustPage?.isLive == true, isRust)
            return hand
        }
        for (swift, rust) in zip(hands[0].seen, hands[1].seen) {
            let differing = points.indices.filter { at in zip(swift.colors[at], rust.colors[at]).contains { abs($0 - $1) > tolerance } }
            XCTAssertLessThanOrEqual(differing.count, spare, "\(swift.step): \(differing.prefix(6).map { "(\(Int(points[$0].x)), \(Int(points[$0].y))) Swift \(swift.colors[$0]) Rust \(rust.colors[$0])" })")
        }
        return Dictionary(hands[0].seen.map { ($0.step, $0.colors) }, uniquingKeysWith: { $1 })
    }
}
#endif

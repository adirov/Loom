import XCTest
import LoomCore
@testable import LoomUI

final class DocumentModalActionPolicyTests: XCTestCase {
    func testBindingConfigCoversFlagsUnknownKeysAndFallbacks() {
        typealias Bindings = LoomDocumentModal.Bindings
        let flags = LoomRecord(["any": .bool(true), "escape": .bool(true), "enter": .bool(true), "pointer": .bool(true), "responder": .bool(true)])
        for name in ["any", "escape", "enter", "pointer", "responder"] {
            XCTAssertTrue(Bindings.enabled(name, in: flags))
            XCTAssertFalse(Bindings.enabled(name, in: LoomRecord([name: .bool(false)])))
        }
        XCTAssertFalse(Bindings.enabled("unknown", in: flags))
        XCTAssertFalse(Bindings.enabled("preview", in: LoomRecord(["preview": .bool(true)])))
        XCTAssertEqual(Bindings.fallback(for: "any"), .rejected)
        XCTAssertEqual(Bindings.fallback(for: "pointer"), .rejected)
        XCTAssertEqual(Bindings.fallback(for: "escape"), .invokeNext)
        XCTAssertEqual(Bindings.fallback(for: "enter"), .invokeNext)
        XCTAssertEqual(Bindings.fallback(for: "unknown"), .invokeNext)
    }

    func testSizeModesClassifyKnownAndUnknownNames() {
        for mode in ["measure", "window", "clip", "unknown", nil] {
            var calls: [String] = []
            LoomDocumentModal.applySize(mode, measure: { calls.append("measure") }, window: { calls.append("window") }, clip: { calls.append("clip") })
            XCTAssertEqual(calls, mode == "unknown" ? [] : [mode].compactMap { $0 })
        }
    }

    func testDismissActionCoversAllKindsAndLandingCancellation() throws {
        let view = LoomPlatformView(frame: .zero), layer = LoomPlatformLayer()
        let from = CGRect(x: 12, y: 19, width: 10, height: 20), to = CGRect(x: 40, y: 20, width: 70, height: 80)
        let cases: [(LoomDocumentModal.Dismissal, [String])] = [
            (.common, ["animate"]), (.noMorph, ["animate"]), (.noneDelayed(duration: 0.2), ["delay"]),
            (.animateBackground, ["animate"]), (.scaleToRect(to, view), ["animate", "view"]),
            (.scaleLayerToRect(to, layer, view, from), ["animate", "layer"])
        ]
        for (dismissal, expected) in cases {
            var isClosing = false
            let closing = try XCTUnwrap(LoomDocumentModal.Closing(dismissal, isClosing: &isClosing))
            XCTAssertFalse(closing.cancelsMorph(live: false, heldRegionLands: false))
            XCTAssertTrue(closing.cancelsMorph(live: true, heldRegionLands: false))
            XCTAssertTrue(closing.cancelsMorph(live: false, heldRegionLands: true))
            for duration in [nil, 0.3] {
                var events: [String] = []
                closing.finish(layerMotion: duration, delayed: { delay in
                    XCTAssertEqual(delay, 0.2)
                    events.append("delay")
                }, animate: { motion in
                    XCTAssertEqual(motion, duration)
                    events.append("animate")
                }, flyView: { target, destination in
                    XCTAssertTrue(target === view && destination == to)
                    events.append("view")
                }, flyLayer: { target, rect, source, destination in
                    XCTAssertTrue(target === layer && source === view && rect == from && destination == to)
                    events.append("layer")
                })
                XCTAssertEqual(events, expected)
            }
        }
    }

    func testLayerFlightChecksRect() {
        XCTAssertFalse(LoomDocumentModal.Closing.shouldFlyLayer(oldRect: .zero))
        XCTAssertTrue(LoomDocumentModal.Closing.shouldFlyLayer(oldRect: CGRect(x: 1, y: 2, width: 3, height: 4)))
    }
}

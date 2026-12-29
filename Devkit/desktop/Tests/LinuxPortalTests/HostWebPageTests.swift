import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebPageTests: XCTestCase {
    private final class Pane: HostWebPane {
        weak var page: HostWebPage?
        var onWithdraw: () -> Void = {}
        var frame = CGRect.zero, isHidden = false, alphaValue: CGFloat = 1
        var bounds: CGRect { frame }
        var exposedBounds: CGRect { frame }
        let isConcealed = false, isFlipped = true, hostWindow: PlatformWindow? = nil, parentHost: PlatformHost? = nil, subhosts: [PlatformHost] = []
        let pasteTitle = "Insert"
        var isDark = false
        func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void) {}
        func withdrawOptions() { onWithdraw() }
        func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool { false }
        func isWithin(_ ancestor: PlatformHost) -> Bool { false }
        func point(_ point: CGPoint, toHost target: PlatformHost?) -> CGPoint { point }
        func point(_ point: CGPoint, fromHost source: PlatformHost?) -> CGPoint { point }
        func rect(_ rect: CGRect, toHost target: PlatformHost?) -> CGRect { rect }
        func rect(_ rect: CGRect, fromHost source: PlatformHost?) -> CGRect { rect }
        func attachSlot(_ slot: PlatformHost, below sibling: PlatformHost?) {}
        func removeFromSuperview() {}
        func deliver(_ event: PlatformInputEvent) {}
        func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    private final class Client: LinuxWebPageClient {
        var onCrashed: () -> Void = {}
        var crashCount = 0

        func receive(_ event: LinuxWebEvent) {
            if case .crashed = event {
                crashCount += 1
                onCrashed()
            }
        }
    }

    func testEndReleasesFocusAndHoldBeforeCleanupAndCrashedEvent() {
        let pane = Pane()
        let client = Client()
        var steps: [String] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { steps.append("focus:\($0)") },
            releaseHold: { steps.append("hold:\($0)") }
        )
        defer { page.close() }
        pane.onWithdraw = { steps.append("withdraw") }
        client.onCrashed = { steps.append("crashed") }

        page.receive("field", ["field": ["x": 1, "y": 2, "height": 16, "size": 12]])
        page.compose("a")
        page.receive("fullscreen", ["value": true])
        XCTAssertNotNil(page.field)
        XCTAssertEqual(page.composed, "a")

        page.end()

        XCTAssertEqual(steps, ["focus:\(page.id)", "hold:\(page.id)", "withdraw", "crashed"])
        XCTAssertNil(page.field)
        XCTAssertEqual(page.composed, "")
        XCTAssertEqual(client.crashCount, 1)
    }

    func testCrashEventReleasesFocusAndHold() {
        let pane = Pane()
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )
        defer { page.close() }

        page.receive("crashed", ["event": "crashed", "page": Int(page.id)])

        XCTAssertEqual(releasedFocus, [page.id])
        XCTAssertEqual(releasedHold, [page.id])
        XCTAssertEqual(client.crashCount, 1)
    }

    func testEndAfterCloseDoesNotReleaseZeroID() {
        let pane = Pane()
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )

        page.close()
        page.end()

        XCTAssertEqual(releasedFocus, [])
        XCTAssertEqual(releasedHold, [])
        XCTAssertEqual(client.crashCount, 0)
    }
}

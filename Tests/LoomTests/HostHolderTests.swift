import Foundation
import XCTest
@testable import LoomCore

final class HostHolderTests: XCTestCase {
    private final class Host: LoomHost, LoomFocusTarget {
        var frame = CGRect.zero
        var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }
        var isHidden = false
        var childHosts: [LoomHost] = []
        func removeFromSuperview() {}
    }

    private final class Layer: LoomHostLayer {
        var frame = CGRect.zero, bounds = CGRect.zero
        var isHidden = false
        func removeFromSuperlayer() {}
    }

    private final class Input: LoomHostHolder, LoomFocusTargetHolder {
        let nativeHost: LoomHost = Host()
        var focusTarget: LoomFocusTarget? { nativeHost.isHidden ? nil : nativeHost as? LoomFocusTarget }
    }

    private final class Picture: LoomHostLayerHolder {
        let nativeContent: LoomHostLayer = Layer()
    }

    private final class Film: LoomHostLayerHolder {
        let nativeContent: LoomHostLayer = Layer()
        weak var host: LoomHost?
        func attached(to host: LoomHost?) { self.host = host }
    }

    func testHoldersNeedNoAppleFramework() {
        let input = Input()
        XCTAssertTrue(input.focusTarget === input.nativeHost)
        input.nativeHost.isHidden = true
        XCTAssertNil(input.focusTarget)
        let film = Film(), host = Host()
        let holders: [LoomHostLayerHolder] = [Picture(), film]
        holders.forEach { $0.attached(to: host) }
        XCTAssertTrue(film.host === host)
        holders.forEach { $0.attached(to: nil) }
        XCTAssertNil(film.host)
    }
}

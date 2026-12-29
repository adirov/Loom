import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostMediaBusTests: XCTestCase {
    private let wake = HostMainQueue.wake

    override func setUp() {
        HostMainQueue.wake = {}
    }

    override func tearDown() {
        HostMediaBus.current?.receive(8, value: 0, track: "")
        HostMediaBus.calls.sync {}
        HostMainQueue.wake = wake
    }

    func testBusLostClearsSingletonSynchronously() throws {
        let first = try XCTUnwrap(HostMediaBus.connect(using: { true }))
        XCTAssertTrue(HostMediaBus.current === first)

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        HostMediaBus.calls.async {
            entered.signal()
            release.wait()
        }
        entered.wait()

        first.receive(8, value: 0, track: "")
        XCTAssertNil(HostMediaBus.current)

        release.signal()
        HostMediaBus.calls.sync {}
        XCTAssertNil(HostMediaBus.current)

        let second = try XCTUnwrap(HostMediaBus.connect(using: { true }))
        XCTAssertFalse(first === second)
        XCTAssertTrue(HostMediaBus.current === second)
    }

    func testStaleBusLostDoesNotClearNewerSingleton() throws {
        let first = try XCTUnwrap(HostMediaBus.connect(using: { true }))
        first.receive(8, value: 0, track: "")
        HostMediaBus.calls.sync {}

        let second = try XCTUnwrap(HostMediaBus.connect(using: { true }))
        XCTAssertFalse(first === second)
        XCTAssertTrue(HostMediaBus.current === second)

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        HostMediaBus.calls.async {
            entered.signal()
            release.wait()
        }
        entered.wait()

        first.receive(8, value: 0, track: "")
        XCTAssertTrue(HostMediaBus.current === second)

        release.signal()
        HostMediaBus.calls.sync {}
        XCTAssertTrue(HostMediaBus.current === second)
    }
}

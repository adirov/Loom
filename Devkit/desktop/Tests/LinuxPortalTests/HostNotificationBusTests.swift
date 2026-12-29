import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostNotificationBusTests: XCTestCase {
    func testConnectionLossClearsBufferedNames() {
        var sentIDs: [UInt32] = []
        let bus = HostNotificationBus(
            askCapabilities: {
                sentIDs.append($0)
                return true
            }
        )

        bus.receive(1, id: 2, code: 0, text: "stale")
        bus.receive(8, id: 0, code: 0, text: "")

        bus.capabilities { _ in }
        var second: [String]?
        bus.capabilities { second = $0 }
        XCTAssertEqual(sentIDs, [1, 2])

        bus.receive(1, id: 2, code: 0, text: "body")
        bus.receive(2, id: 2, code: 1, text: "")
        XCTAssertEqual(second, ["body"])
    }

    func testConnectionLossAnswersPendingCallsBeforeServerChanged() {
        var sentIDs: [UInt32] = []
        let bus = HostNotificationBus(
            askCapabilities: {
                sentIDs.append($0)
                return true
            },
            askInhibited: { _ in true }
        )

        var events: [String] = []
        var retried: [String]?
        let observation = bus.observe { signal in
            if case .serverChanged = signal {
                events.append("serverChanged")
                bus.capabilities { retried = $0 }
            }
        }
        defer { observation.cancel() }

        bus.capabilities { events.append("cap:\($0 == nil ? "nil" : "value")") }
        bus.isInhibited { events.append("inh:\($0 == nil ? "nil" : "value")") }
        bus.receive(1, id: sentIDs[0], code: 0, text: "body")
        bus.receive(8, id: 0, code: 0, text: "")

        XCTAssertEqual(events, ["cap:nil", "inh:nil", "serverChanged"])
        XCTAssertEqual(sentIDs.count, 2)

        bus.receive(1, id: sentIDs[1], code: 0, text: "actions")
        bus.receive(2, id: sentIDs[1], code: 1, text: "")
        XCTAssertEqual(retried, ["actions"])
    }

    func testConnectionLossClearsSingletonBeforeNotifying() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        guard let first = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected first connection")
        }
        XCTAssertTrue(HostNotificationBus.current === first)

        var openCalls = 0
        XCTAssertTrue(HostNotificationBus.connect {
            openCalls += 1
            return false
        } === first)
        XCTAssertEqual(openCalls, 0)

        var sawNilCurrent = false
        var reconnected: HostNotificationBus?
        let observation = first.observe { signal in
            if case .serverChanged = signal {
                sawNilCurrent = HostNotificationBus.current == nil
                reconnected = HostNotificationBus.connect(open: { true })
            }
        }
        defer { observation.cancel() }

        first.receive(8, id: 0, code: 0, text: "")

        XCTAssertTrue(sawNilCurrent)
        XCTAssertNotNil(reconnected)
        XCTAssertFalse(reconnected === first)
        XCTAssertTrue(HostNotificationBus.current === reconnected)
    }

    func testStaleConnectionLossDoesNotClearNewerSingleton() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        guard let first = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected first connection")
        }
        first.receive(8, id: 0, code: 0, text: "")
        XCTAssertNil(HostNotificationBus.current)

        guard let second = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected second connection")
        }
        XCTAssertFalse(second === first)

        first.receive(8, id: 0, code: 0, text: "")
        XCTAssertTrue(HostNotificationBus.current === second)
    }

    func testFailedConnectLeavesSingletonNil() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        XCTAssertNil(HostNotificationBus.connect(open: { false }))
        XCTAssertNil(HostNotificationBus.current)

        guard let bus = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected connection after failure")
        }
        XCTAssertTrue(HostNotificationBus.current === bus)
    }
}

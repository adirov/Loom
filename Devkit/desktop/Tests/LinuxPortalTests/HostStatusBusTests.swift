import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostStatusBusTests: XCTestCase {
    private let wake = HostMainQueue.wake

    override func setUp() {
        HostMainQueue.wake = {}
    }

    override func tearDown() {
        HostStatusBus.current?.receive(5, id: 0)
        HostStatusBus.calls.sync {}
        HostMainQueue.wake = wake
    }

    func testStaleClosedDoesNotClearNewerSingleton() throws {
        let first = try XCTUnwrap(HostStatusBus.connect(using: { true }))
        XCTAssertTrue(HostStatusBus.current === first)

        first.receive(5, id: 0)
        XCTAssertNil(HostStatusBus.current)

        let second = try XCTUnwrap(HostStatusBus.connect(using: { true }))
        XCTAssertFalse(first === second)
        XCTAssertTrue(HostStatusBus.current === second)

        first.receive(5, id: 0)
        XCTAssertTrue(HostStatusBus.current === second)

        let reconnected = try XCTUnwrap(HostStatusBus.connect(using: { true }))
        XCTAssertTrue(reconnected === second)
    }

    func testStaleQueuedOperationsDoNotTouchNewerTray() throws {
        let lock = NSLock()
        var firstCalls: [String] = []
        var secondCalls: [String] = []
        var wakeCount = 0

        let first = try XCTUnwrap(HostStatusBus.connect(using: { true }) {
            HostStatusBus(
                addSeparator: { _, _ in lock.withLock { firstCalls.append("separator") } },
                addCommand: { _, _, _, _, _ in lock.withLock { firstCalls.append("command") } },
                publishItem: { id, _, _, _ in lock.withLock { firstCalls.append("publish:\(id)") } },
                registerItem: {
                    lock.withLock { firstCalls.append("register") }
                    return true
                },
                withdrawItem: { lock.withLock { firstCalls.append("withdraw") } }
            )
        })

        let menu = [
            PlatformStatusMenuItem(id: "open", title: "Open"),
            PlatformStatusMenuItem.separator(id: "sep"),
        ]
        let firstItem = StatusNotifierItemDescriptor(id: "first", title: "First", iconName: nil, tooltip: "", menu: menu)
        let secondItem = StatusNotifierItemDescriptor(id: "second", title: "Second", iconName: nil, tooltip: "", menu: menu)

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        HostStatusBus.calls.async {
            entered.signal()
            release.wait()
        }
        entered.wait()

        let replied = expectation(description: "stale register replies false")
        var replyValue: Bool?
        first.register(firstItem) { accepted in
            replyValue = accepted
            replied.fulfill()
        }
        first.update(firstItem)
        first.remove()

        first.receive(5, id: 0)
        XCTAssertNil(HostStatusBus.current)

        let second = try XCTUnwrap(HostStatusBus.connect(using: { true }) {
            HostStatusBus(
                addSeparator: { _, _ in lock.withLock { secondCalls.append("separator") } },
                addCommand: { _, _, _, _, _ in lock.withLock { secondCalls.append("command") } },
                publishItem: { id, _, _, _ in lock.withLock { secondCalls.append("publish:\(id)") } },
                registerItem: {
                    lock.withLock { secondCalls.append("register") }
                    return true
                },
                withdrawItem: { lock.withLock { secondCalls.append("withdraw") } }
            )
        })
        XCTAssertFalse(first === second)
        XCTAssertTrue(HostStatusBus.current === second)

        second.update(secondItem)
        XCTAssertTrue(lock.withLock { secondCalls.isEmpty })

        HostMainQueue.wake = { lock.withLock { wakeCount += 1 } }
        release.signal()
        HostStatusBus.calls.sync {}

        wait(for: [replied], timeout: 5)
        XCTAssertEqual(replyValue, false)
        XCTAssertGreaterThanOrEqual(lock.withLock { wakeCount }, 1)
        XCTAssertTrue(lock.withLock { firstCalls.isEmpty })
        XCTAssertEqual(lock.withLock { secondCalls }, ["command", "separator", "publish:second"])
    }
}

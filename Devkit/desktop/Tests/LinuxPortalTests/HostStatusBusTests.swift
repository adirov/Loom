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

    private func drainMainQueue() {
        let drained = expectation(description: "drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 5)
    }

    private func descriptor(_ menu: [PlatformStatusMenuItem]) -> StatusNotifierItemDescriptor {
        StatusNotifierItemDescriptor(id: "tray", title: "Tray", iconName: nil, tooltip: "", menu: menu)
    }

    func testMenuUpdatePrunesRemovedItemsAndDoesNotReuseIDs() throws {
        let lock = NSLock()
        var commands: [(Int32, String)] = []
        var separators: [Int32] = []
        var events: [StatusNotifierEvent] = []

        let bus = try XCTUnwrap(HostStatusBus.connect(using: { true }) {
            HostStatusBus(
                addSeparator: { id, _ in lock.withLock { separators.append(id) } },
                addCommand: { id, _, title, _, _ in lock.withLock { commands.append((id, title)) } },
                publishItem: { _, _, _, _ in },
                registerItem: { true },
                withdrawItem: {}
            )
        })
        let token = bus.observe { event in lock.withLock { events.append(event) } }
        defer { token.cancel() }

        let oldChild = PlatformStatusMenuItem(id: "old-child", title: "Old Child")
        let oldMenu = [
            PlatformStatusMenuItem(id: "old", title: "Old", children: [oldChild]),
            PlatformStatusMenuItem.separator(id: "sep"),
        ]
        bus.update(descriptor(oldMenu))
        HostStatusBus.calls.sync {}

        let oldCommands = lock.withLock {
            let snapshot = commands
            commands.removeAll()
            return snapshot
        }
        let oldSeparators = lock.withLock {
            let snapshot = separators
            separators.removeAll()
            return snapshot
        }
        let oldID = try XCTUnwrap(oldCommands.first { $0.1 == "Old" }?.0)
        let oldChildID = try XCTUnwrap(oldCommands.first { $0.1 == "Old Child" }?.0)
        let oldSeparatorID = try XCTUnwrap(oldSeparators.first)

        bus.update(descriptor([PlatformStatusMenuItem(id: "new", title: "New")]))
        HostStatusBus.calls.sync {}

        let newID = try XCTUnwrap(lock.withLock {
            let id = commands.first { $0.1 == "New" }?.0
            commands.removeAll()
            return id
        })

        bus.receive(4, id: oldID)
        bus.receive(4, id: oldChildID)
        bus.receive(4, id: oldSeparatorID)
        bus.receive(4, id: newID)
        drainMainQueue()

        XCTAssertEqual(lock.withLock { events }, [.menuItem("new")])
        lock.withLock { events.removeAll() }

        bus.update(descriptor([
            PlatformStatusMenuItem(id: "new", title: "New"),
            PlatformStatusMenuItem(id: "old", title: "Old"),
            PlatformStatusMenuItem.separator(id: "sep"),
        ]))
        HostStatusBus.calls.sync {}

        let readdedCommands = lock.withLock {
            let snapshot = commands
            commands.removeAll()
            return snapshot
        }
        let readdedSeparators = lock.withLock {
            let snapshot = separators
            separators.removeAll()
            return snapshot
        }
        let keptNewID = try XCTUnwrap(readdedCommands.first { $0.1 == "New" }?.0)
        let readdedOldID = try XCTUnwrap(readdedCommands.first { $0.1 == "Old" }?.0)
        let readdedSeparatorID = try XCTUnwrap(readdedSeparators.first)

        XCTAssertEqual(keptNewID, newID)
        XCTAssertNotEqual(readdedOldID, oldID)
        XCTAssertNotEqual(readdedOldID, newID)
        XCTAssertNotEqual(readdedSeparatorID, oldSeparatorID)

        bus.receive(4, id: oldID)
        bus.receive(4, id: readdedOldID)
        drainMainQueue()

        XCTAssertEqual(lock.withLock { events }, [.menuItem("old")])
    }

    func testEmptyMenuPrunesAllPreviousItems() throws {
        let lock = NSLock()
        var commands: [(Int32, String)] = []
        var events: [StatusNotifierEvent] = []

        let bus = try XCTUnwrap(HostStatusBus.connect(using: { true }) {
            HostStatusBus(
                addSeparator: { _, _ in },
                addCommand: { id, _, title, _, _ in lock.withLock { commands.append((id, title)) } },
                publishItem: { _, _, _, _ in },
                registerItem: { true },
                withdrawItem: {}
            )
        })
        let token = bus.observe { event in lock.withLock { events.append(event) } }
        defer { token.cancel() }

        bus.update(descriptor([
            PlatformStatusMenuItem(id: "first", title: "First"),
            PlatformStatusMenuItem(id: "second", title: "Second"),
        ]))
        HostStatusBus.calls.sync {}

        let previousIDs = lock.withLock {
            let ids = commands.map { $0.0 }
            commands.removeAll()
            return ids
        }
        XCTAssertEqual(previousIDs.count, 2)

        bus.update(descriptor([]))
        HostStatusBus.calls.sync {}

        for id in previousIDs {
            bus.receive(4, id: id)
        }
        drainMainQueue()

        XCTAssertTrue(lock.withLock { events.isEmpty })
    }
}

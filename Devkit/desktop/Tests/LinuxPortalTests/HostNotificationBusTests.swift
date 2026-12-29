import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostNotificationBusTests: XCTestCase {
    func testConnectionLossClearsBufferedNames() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var firstSent: [UInt32] = []
        guard let first = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(askCapabilities: {
                firstSent.append($0)
                return true
            })
        }) else {
            return XCTFail("expected first connection")
        }

        first.receive(1, id: 2, code: 0, text: "stale")
        first.receive(8, id: 0, code: 0, text: "")

        var staleReply: [String]?? = .some(["sentinel"])
        first.capabilities { staleReply = .some($0) }
        XCTAssertTrue(staleReply == .some(nil))
        XCTAssertEqual(firstSent, [])

        var sentIDs: [UInt32] = []
        guard let bus = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(askCapabilities: {
                sentIDs.append($0)
                return true
            })
        }) else {
            return XCTFail("expected second connection")
        }

        bus.capabilities { _ in }
        var second: [String]?
        bus.capabilities { second = $0 }
        XCTAssertEqual(sentIDs, [1, 2])

        bus.receive(1, id: 2, code: 0, text: "body")
        bus.receive(2, id: 2, code: 1, text: "")
        XCTAssertEqual(second, ["body"])
    }

    func testConnectionLossAnswersPendingCallsBeforeServerChanged() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var firstIDs: [UInt32] = []
        var secondIDs: [UInt32] = []
        guard let bus = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(
                askCapabilities: {
                    firstIDs.append($0)
                    return true
                },
                askInhibited: { _ in true }
            )
        }) else {
            return XCTFail("expected first connection")
        }

        var events: [String] = []
        var staleReply: [String]?? = .some(["sentinel"])
        var reconnected: HostNotificationBus?
        var retried: [String]?
        let observation = bus.observe { signal in
            if case .serverChanged = signal {
                events.append("serverChanged")
                bus.capabilities { staleReply = .some($0) }
                reconnected = HostNotificationBus.connect(open: { true }, make: {
                    HostNotificationBus(askCapabilities: {
                        secondIDs.append($0)
                        return true
                    })
                })
                reconnected?.capabilities { retried = $0 }
            }
        }
        defer { observation.cancel() }

        bus.capabilities { events.append("cap:\($0 == nil ? "nil" : "value")") }
        bus.isInhibited { events.append("inh:\($0 == nil ? "nil" : "value")") }
        bus.receive(1, id: firstIDs[0], code: 0, text: "body")
        bus.receive(8, id: 0, code: 0, text: "")

        XCTAssertEqual(events, ["cap:nil", "inh:nil", "serverChanged"])
        XCTAssertTrue(staleReply == .some(nil))
        XCTAssertEqual(firstIDs.count, 1)
        XCTAssertEqual(secondIDs.count, 1)

        reconnected?.receive(1, id: secondIDs[0], code: 0, text: "actions")
        reconnected?.receive(2, id: secondIDs[0], code: 1, text: "")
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

    func testLostOrSupersededInstanceSkipsCallsAndRepliesNil() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var capCalls = 0
        var inhCalls = 0
        guard let first = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(
                askCapabilities: { _ in
                    capCalls += 1
                    return true
                },
                askInhibited: { _ in
                    inhCalls += 1
                    return true
                }
            )
        }) else {
            return XCTFail("expected first connection")
        }

        let call = DesktopNotificationCall(
            PlatformNotificationRequest(identifier: "1", title: "Hi", body: "Body", dismissButtonTitle: "Dismiss"),
            reply: nil,
            capabilities: DesktopNotificationCapabilities(["body", "actions", "sound"])
        )
        first.receive(8, id: 0, code: 0, text: "")

        var lostCap: [String]?? = .some(["sentinel"])
        var lostInh: Bool?? = .some(true)
        var lostNotify: UInt32?? = .some(7)
        first.capabilities { lostCap = .some($0) }
        first.isInhibited { lostInh = .some($0) }
        first.notify(call, replaces: 0) { lostNotify = .some($0) }
        first.close(id: 42)
        XCTAssertTrue(lostCap == .some(nil))
        XCTAssertTrue(lostInh == .some(nil))
        XCTAssertTrue(lostNotify == .some(nil))
        XCTAssertEqual(capCalls, 0)
        XCTAssertEqual(inhCalls, 0)

        guard let second = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected second connection")
        }
        XCTAssertTrue(HostNotificationBus.current === second)

        var staleCap: [String]?? = .some(["sentinel"])
        var staleInh: Bool?? = .some(true)
        var staleNotify: UInt32?? = .some(7)
        first.capabilities { staleCap = .some($0) }
        first.isInhibited { staleInh = .some($0) }
        first.notify(call, replaces: 0) { staleNotify = .some($0) }
        first.close(id: 42)
        XCTAssertTrue(staleCap == .some(nil))
        XCTAssertTrue(staleInh == .some(nil))
        XCTAssertTrue(staleNotify == .some(nil))
        XCTAssertEqual(capCalls, 0)
        XCTAssertEqual(inhCalls, 0)
    }

    func testUnconnectedInstanceSkipsCallsAndRepliesNil() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var capCalls = 0
        var inhCalls = 0
        let bus = HostNotificationBus(
            askCapabilities: { _ in
                capCalls += 1
                return true
            },
            askInhibited: { _ in
                inhCalls += 1
                return true
            }
        )
        let call = DesktopNotificationCall(
            PlatformNotificationRequest(identifier: "1", title: "Hi", body: "Body"),
            reply: nil,
            capabilities: DesktopNotificationCapabilities(["body"])
        )

        var capReply: [String]?? = .some(["sentinel"])
        var inhReply: Bool?? = .some(true)
        var notifyReply: UInt32?? = .some(7)
        bus.capabilities { capReply = .some($0) }
        bus.isInhibited { inhReply = .some($0) }
        bus.notify(call, replaces: 0) { notifyReply = .some($0) }
        bus.close(id: 9)

        XCTAssertTrue(capReply == .some(nil))
        XCTAssertTrue(inhReply == .some(nil))
        XCTAssertTrue(notifyReply == .some(nil))
        XCTAssertEqual(capCalls, 0)
        XCTAssertEqual(inhCalls, 0)
    }

    func testPauseNotifyAfterFirstActionDisconnectAndReconnectNeverSendsOnNewConnection() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        let stateLock = NSLock()
        var firstActions: [String] = []
        var firstTextCount = 0
        var firstFlagCount = 0
        var firstSendCount = 0
        var firstReplyCount = 0
        var firstReply: UInt32?? = .some(7)
        var secondSendCount = 0
        var secondOpenCount = 0
        var reconnected: HostNotificationBus?

        let paused = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let notifyDone = DispatchSemaphore(value: 0)
        let reconnectDone = DispatchSemaphore(value: 0)

        let second = HostNotificationBus(sendNotification: { _, _, _, _ in
            stateLock.withLock { secondSendCount += 1 }
            return true
        })

        guard let first = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(
                addAction: { name, _ in
                    let shouldPause = stateLock.withLock {
                        firstActions.append(name)
                        return firstActions.count == 1
                    }
                    if shouldPause {
                        paused.signal()
                        release.wait()
                    }
                },
                addText: { _, _ in stateLock.withLock { firstTextCount += 1 } },
                addFlag: { _, _ in stateLock.withLock { firstFlagCount += 1 } },
                sendNotification: { _, _, _, _ in
                    stateLock.withLock { firstSendCount += 1 }
                    return true
                }
            )
        }) else {
            return XCTFail("expected first connection")
        }

        let call = DesktopNotificationCall(
            PlatformNotificationRequest(identifier: "1", title: "Hi", body: "Body", dismissButtonTitle: "Dismiss"),
            reply: nil,
            capabilities: DesktopNotificationCapabilities(["body", "actions", "sound"])
        )
        XCTAssertGreaterThanOrEqual(call.actions.count, 4)

        var notifyPending = true
        var reconnectPending = false
        defer {
            release.signal()
            if notifyPending { XCTAssertEqual(notifyDone.wait(timeout: .now() + 5), .success) }
            if reconnectPending { XCTAssertEqual(reconnectDone.wait(timeout: .now() + 5), .success) }
        }

        DispatchQueue.global().async {
            defer { notifyDone.signal() }
            first.notify(call, replaces: 0) { value in
                stateLock.withLock {
                    firstReplyCount += 1
                    firstReply = .some(value)
                }
            }
        }

        XCTAssertEqual(paused.wait(timeout: .now() + 5), .success)

        first.receive(8, id: 0, code: 0, text: "")
        XCTAssertNil(HostNotificationBus.current)
        stateLock.withLock {
            XCTAssertEqual(firstReplyCount, 1)
            XCTAssertTrue(firstReply == .some(nil))
        }

        reconnectPending = true
        DispatchQueue.global().async {
            defer { reconnectDone.signal() }
            let bus = HostNotificationBus.connect(
                open: {
                    stateLock.withLock { secondOpenCount += 1 }
                    return true
                },
                make: { second }
            )
            stateLock.withLock { reconnected = bus }
        }

        XCTAssertEqual(reconnectDone.wait(timeout: .now() + 0.15), .timedOut)
        stateLock.withLock { XCTAssertEqual(secondOpenCount, 0) }
        XCTAssertNil(HostNotificationBus.current)

        release.signal()

        XCTAssertEqual(notifyDone.wait(timeout: .now() + 5), .success)
        notifyPending = false
        XCTAssertEqual(reconnectDone.wait(timeout: .now() + 5), .success)
        reconnectPending = false

        stateLock.withLock {
            XCTAssertEqual(firstActions.count, 1)
            XCTAssertEqual(firstTextCount, 0)
            XCTAssertEqual(firstFlagCount, 0)
            XCTAssertEqual(firstSendCount, 0)
            XCTAssertEqual(secondSendCount, 0)
            XCTAssertEqual(firstReplyCount, 1)
            XCTAssertTrue(firstReply == .some(nil))
            XCTAssertEqual(secondOpenCount, 1)
            XCTAssertTrue(reconnected === second)
        }
        XCTAssertTrue(HostNotificationBus.current === second)
    }

    func testSynchronousCapabilitiesReplyIsReentrant() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        let stateLock = NSLock()
        weak var weakBus: HostNotificationBus?
        var capabilitiesReply: [String]?
        var inhibitedReply: Bool?? = .some(false)
        var notifyReply: UInt32?? = .some(0)
        var closedIDs: [UInt32] = []
        var sentIDs: [UInt32] = []
        var reentrantConnectSame = false

        guard let bus = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(
                askCapabilities: { id in
                    weakBus?.receive(1, id: id, code: 0, text: "actions")
                    weakBus?.receive(1, id: id, code: 0, text: "body")
                    weakBus?.receive(2, id: id, code: 1, text: "")
                    return true
                },
                askInhibited: { id in
                    weakBus?.receive(9, id: id, code: 2, text: "")
                    return true
                },
                addAction: { _, _ in },
                addText: { _, _ in },
                addFlag: { _, _ in },
                sendNotification: { id, _, _, _ in
                    stateLock.withLock { sentIDs.append(id) }
                    weakBus?.receive(3, id: id, code: 11, text: "")
                    return true
                },
                closeNotification: { id in
                    stateLock.withLock { closedIDs.append(id) }
                }
            )
        }) else {
            return XCTFail("expected connection")
        }
        weakBus = bus

        let call = DesktopNotificationCall(
            PlatformNotificationRequest(identifier: "1", title: "Hi", body: "Body"),
            reply: nil,
            capabilities: DesktopNotificationCapabilities(["body"])
        )
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            defer { done.signal() }
            bus.capabilities { names in
                stateLock.withLock { capabilitiesReply = names }
                let again = HostNotificationBus.connect(open: { false })
                stateLock.withLock { reentrantConnectSame = again === weakBus }
                weakBus?.isInhibited { value in stateLock.withLock { inhibitedReply = .some(value) } }
                weakBus?.notify(call, replaces: 0) { value in stateLock.withLock { notifyReply = .some(value) } }
                weakBus?.close(id: 7)
            }
        }

        XCTAssertEqual(done.wait(timeout: .now() + 5), .success)
        stateLock.withLock {
            XCTAssertEqual(capabilitiesReply, ["actions", "body"])
            XCTAssertTrue(reentrantConnectSame)
            XCTAssertTrue(inhibitedReply == .some(true))
            XCTAssertEqual(sentIDs.count, 1)
            XCTAssertTrue(notifyReply == .some(11))
            XCTAssertEqual(closedIDs, [7])
        }
    }

    func testReconnectWaitsForInFlightCloseCapabilitiesAndInhibited() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        enum Operation: CaseIterable {
            case close
            case capabilities
            case inhibited
        }

        for operation in Operation.allCases {
            let stateLock = NSLock()
            let paused = DispatchSemaphore(value: 0)
            let release = DispatchSemaphore(value: 0)
            let callDone = DispatchSemaphore(value: 0)
            let reconnectDone = DispatchSemaphore(value: 0)
            var secondOpenCount = 0
            var reconnected: HostNotificationBus?
            var replyCount = 0
            var capReply: [String]?? = .some(["sentinel"])
            var inhReply: Bool?? = .some(true)

            let second = HostNotificationBus()
            guard let first = HostNotificationBus.connect(open: { true }, make: {
                HostNotificationBus(
                    askCapabilities: { _ in
                        guard operation == .capabilities else { return true }
                        paused.signal()
                        release.wait()
                        return false
                    },
                    askInhibited: { _ in
                        guard operation == .inhibited else { return true }
                        paused.signal()
                        release.wait()
                        return false
                    },
                    closeNotification: { _ in
                        guard operation == .close else { return }
                        paused.signal()
                        release.wait()
                    }
                )
            }) else {
                return XCTFail("expected first connection for \(operation)")
            }

            var callPending = true
            var reconnectPending = false
            defer {
                release.signal()
                if callPending { XCTAssertEqual(callDone.wait(timeout: .now() + 5), .success) }
                if reconnectPending { XCTAssertEqual(reconnectDone.wait(timeout: .now() + 5), .success) }
                HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "")
            }

            DispatchQueue.global().async {
                defer { callDone.signal() }
                switch operation {
                case .close:
                    first.close(id: 99)
                case .capabilities:
                    first.capabilities { value in
                        stateLock.withLock {
                            replyCount += 1
                            capReply = .some(value)
                        }
                    }
                case .inhibited:
                    first.isInhibited { value in
                        stateLock.withLock {
                            replyCount += 1
                            inhReply = .some(value)
                        }
                    }
                }
            }

            XCTAssertEqual(paused.wait(timeout: .now() + 5), .success)

            first.receive(8, id: 0, code: 0, text: "")
            XCTAssertNil(HostNotificationBus.current)

            reconnectPending = true
            DispatchQueue.global().async {
                defer { reconnectDone.signal() }
                let bus = HostNotificationBus.connect(
                    open: {
                        stateLock.withLock { secondOpenCount += 1 }
                        return true
                    },
                    make: { second }
                )
                stateLock.withLock { reconnected = bus }
            }

            XCTAssertEqual(reconnectDone.wait(timeout: .now() + 0.15), .timedOut)
            stateLock.withLock { XCTAssertEqual(secondOpenCount, 0) }
            XCTAssertNil(HostNotificationBus.current)

            release.signal()

            XCTAssertEqual(callDone.wait(timeout: .now() + 5), .success)
            callPending = false
            XCTAssertEqual(reconnectDone.wait(timeout: .now() + 5), .success)
            reconnectPending = false

            stateLock.withLock {
                XCTAssertEqual(secondOpenCount, 1)
                XCTAssertTrue(reconnected === second)
                if operation == .capabilities {
                    XCTAssertEqual(replyCount, 1)
                    XCTAssertTrue(capReply == .some(nil))
                } else if operation == .inhibited {
                    XCTAssertEqual(replyCount, 1)
                    XCTAssertTrue(inhReply == .some(nil))
                }
            }
            XCTAssertTrue(HostNotificationBus.current === second)
        }
    }

    func testReceiveNameAfterDisconnectIsIgnored() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        guard let bus = HostNotificationBus.connect(open: { true }) else {
            return XCTFail("expected connection")
        }

        bus.receive(8, id: 0, code: 0, text: "")
        bus.receive(1, id: 9, code: 0, text: "late")
        XCTAssertEqual(bus.bufferedNameCount, 0)
    }

    func testUnknownAndFailedCapabilityIDsDoNotPolluteNames() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var sentIDs: [UInt32] = []
        weak var weakBus: HostNotificationBus?
        guard let bus = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(askCapabilities: { id in
                sentIDs.append(id)
                if sentIDs.count == 1 {
                    weakBus?.receive(1, id: id, code: 0, text: "partial")
                    return false
                }
                return true
            })
        }) else {
            return XCTFail("expected connection")
        }
        weakBus = bus

        bus.receive(1, id: 2, code: 0, text: "orphan")
        XCTAssertEqual(bus.bufferedNameCount, 0)

        var failedReply: [String]?? = .some(["sentinel"])
        bus.capabilities { failedReply = .some($0) }
        XCTAssertTrue(failedReply == .some(nil))
        XCTAssertEqual(bus.bufferedNameCount, 0)

        var reply: [String]?
        bus.capabilities { reply = $0 }
        XCTAssertEqual(sentIDs, [1, 2])

        bus.receive(1, id: 2, code: 0, text: "body")
        bus.receive(2, id: 2, code: 1, text: "")
        XCTAssertEqual(reply, ["body"])
        XCTAssertEqual(bus.bufferedNameCount, 0)
    }

    func testCapabilitiesReceivesAllNamesForActiveRequest() {
        defer { HostNotificationBus.current?.receive(8, id: 0, code: 0, text: "") }

        var sentIDs: [UInt32] = []
        guard let bus = HostNotificationBus.connect(open: { true }, make: {
            HostNotificationBus(askCapabilities: { id in
                sentIDs.append(id)
                return true
            })
        }) else {
            return XCTFail("expected connection")
        }

        var reply: [String]?
        bus.capabilities { reply = $0 }
        XCTAssertEqual(sentIDs.count, 1)

        bus.receive(1, id: sentIDs[0], code: 0, text: "actions")
        bus.receive(1, id: sentIDs[0], code: 0, text: "body")
        bus.receive(2, id: sentIDs[0], code: 1, text: "")
        bus.receive(1, id: sentIDs[0], code: 0, text: "late")

        XCTAssertEqual(reply, ["actions", "body"])
        XCTAssertEqual(bus.bufferedNameCount, 0)
    }
}

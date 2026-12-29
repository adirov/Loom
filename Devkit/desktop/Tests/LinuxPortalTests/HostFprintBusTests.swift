import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostFprintBusTests: XCTestCase {
    private let reader = "/net/reactivated/Fprint/Device/0"

    func testFailedCallRestoresPreviousStep() {
        var sent: [(id: UInt32, member: String)] = []
        var failNext = false
        let bus = HostFprintBus { id, member, _ in
            sent.append((id, member))
            return !failNext
        }
        var statuses: [String] = []
        let observation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        defer { observation.cancel() }

        var started: Bool?
        bus.startVerification(device: reader) { started = $0 }
        let startID = sent[0].id
        bus.receive(2, id: startID, code: 1, text: "")
        XCTAssertEqual(started, true)

        failNext = true
        var stopped = false
        bus.stopVerification(device: reader) { stopped = true }
        let failedStopID = sent[1].id
        XCTAssertTrue(stopped)

        bus.receive(3, id: failedStopID, code: 1, text: "verify-no-match")
        bus.receive(3, id: startID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-match:true"])
    }

    func testFailedFirstCallClearsStep() {
        var sentIDs: [UInt32] = []
        let bus = HostFprintBus { id, _, _ in
            sentIDs.append(id)
            return false
        }
        var statuses: [String] = []
        let observation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        defer { observation.cancel() }

        var started: Bool?
        bus.startVerification(device: reader) { started = $0 }
        XCTAssertEqual(started, false)

        bus.receive(3, id: sentIDs[0], code: 1, text: "verify-match")
        XCTAssertEqual(statuses, [])
    }

    func testFailedListEnrolledFingersKeepsActiveStep() {
        var sent: [(id: UInt32, member: String)] = []
        var failNext = false
        let bus = HostFprintBus { id, member, _ in
            sent.append((id, member))
            return !failNext
        }
        var statuses: [String] = []
        let observation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        defer { observation.cancel() }

        bus.startVerification(device: reader) { _ in }
        let startID = sent[0].id

        failNext = true
        var fingers: [String]?
        bus.enrolledFingers(device: reader) { fingers = $0 }
        XCTAssertEqual(fingers, [])

        bus.receive(3, id: startID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-match:true"])
    }

    func testStaleRollbackDoesNotOverwriteNewerStep() {
        var sent: [(id: UInt32, member: String)] = []
        var bus: HostFprintBus!
        var reentered = false
        bus = HostFprintBus { id, member, device in
            sent.append((id, member))
            if member == "VerifyStop" && !reentered {
                reentered = true
                bus.startVerification(device: device) { _ in }
                return false
            }
            return true
        }
        var statuses: [String] = []
        let observation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        defer { observation.cancel() }

        bus.startVerification(device: reader) { _ in }
        let firstID = sent[0].id

        bus.stopVerification(device: reader) {}
        let failedStopID = sent[1].id
        let newestID = sent[2].id

        bus.receive(3, id: firstID, code: 1, text: "verify-no-match")
        bus.receive(3, id: failedStopID, code: 1, text: "verify-unknown-error")
        bus.receive(3, id: newestID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-match:true"])
    }

    func testServiceLossClearsLastStep() {
        var sent: [(id: UInt32, member: String)] = []
        let bus = HostFprintBus { id, member, _ in
            sent.append((id, member))
            return true
        }
        var statuses: [String] = []
        var losses = 0
        let statusObservation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        let lossObservation = bus.onServiceLoss {
            losses += 1
        }
        defer {
            statusObservation.cancel()
            lossObservation.cancel()
        }

        bus.startVerification(device: reader) { _ in }
        let startID = sent[0].id
        bus.receive(2, id: startID, code: 1, text: "")
        bus.receive(3, id: startID, code: 0, text: "verify-retry-scan")

        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertEqual(losses, 1)

        bus.receive(3, id: startID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-retry-scan:false"])

        bus.startVerification(device: reader) { _ in }
        let newStartID = sent[1].id
        bus.receive(2, id: newStartID, code: 1, text: "")
        bus.receive(3, id: newStartID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-retry-scan:false", "verify-match:true"])
    }

    func testServiceLossClearsBufferedTextsBeforeNotifying() {
        var sent: [(id: UInt32, member: String)] = []
        var bus: HostFprintBus!
        var reconnectStarted: Bool?
        bus = HostFprintBus { id, member, _ in
            sent.append((id, member))
            return true
        }
        var statuses: [String] = []
        let statusObservation = bus.onStatus(device: reader) { result, done in
            statuses.append("\(result):\(done)")
        }
        let lossObservation = bus.onServiceLoss {
            bus.startVerification(device: self.reader) { reconnectStarted = $0 }
        }
        defer {
            statusObservation.cancel()
            lossObservation.cancel()
        }

        var found: String? = "initial"
        bus.defaultDevice { found = $0 }
        let findID = sent[0].id
        bus.receive(1, id: findID, code: 0, text: reader)

        bus.receive(4, id: 0, code: 0, text: "")
        let reconnectID = sent[1].id

        bus.receive(2, id: findID, code: 1, text: "")
        XCTAssertNil(found)

        bus.receive(2, id: reconnectID, code: 1, text: "")
        XCTAssertEqual(reconnectStarted, true)
        bus.receive(3, id: reconnectID, code: 1, text: "verify-match")
        XCTAssertEqual(statuses, ["verify-match:true"])
    }

    func testFailedConnectLeavesCurrentNilAndConnectReusesExisting() throws {
        guard HostFprintBus.current == nil else { throw XCTSkip("HostFprintBus already connected") }
        XCTAssertNil(HostFprintBus.connect(open: { false }))
        XCTAssertNil(HostFprintBus.current)

        guard let bus = HostFprintBus.connect(open: { true }) else {
            return XCTFail("expected connection after failure")
        }
        defer { HostFprintBus.clearConnection(bus) }
        XCTAssertTrue(HostFprintBus.current === bus)

        var openCalls = 0
        XCTAssertTrue(HostFprintBus.connect {
            openCalls += 1
            return false
        } === bus)
        XCTAssertEqual(openCalls, 0)

        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertTrue(HostFprintBus.current === bus)
    }
}

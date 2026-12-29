import HostInput
import XCTest
@testable import LinuxPortal

final class HostThumbnailsTests: XCTestCase {
    private let uri = "file:///tmp/a.png"
    private let mimeType = "image/png"
    private let flavor = "normal"

    func testReconnectsAfterIdleDisconnect() {
        let waiting = HostReplies<Void>()
        var connected = false
        var opens = 0
        var lastID: UInt32 = 0

        let connect = { () -> Bool in
            if connected { return true }
            opens += 1
            connected = true
            return true
        }
        let queue = { (id: UInt32, _: String, _: String, _: String) -> Bool in
            guard connected else { return false }
            lastID = id
            return true
        }

        var done1 = 0
        _ = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done1 += 1
        }
        XCTAssertEqual(opens, 1)
        waiting.answer(lastID, ())
        XCTAssertEqual(done1, 1)
        XCTAssertEqual(waiting.count, 0)

        connected = false

        var done2 = 0
        _ = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done2 += 1
        }
        XCTAssertEqual(opens, 2)
        XCTAssertTrue(connected)
        XCTAssertEqual(done2, 0)
        waiting.answer(lastID, ())
        XCTAssertEqual(done2, 1)
    }

    func testLiveSendFailureDoesNotReconnectOrCancel() {
        let waiting = HostReplies<Void>()
        var connected = false
        var opens = 0
        var failNextSend = true
        var cancelled: [UInt32] = []
        var queuedIDs: [UInt32] = []

        let connect = { () -> Bool in
            if connected { return true }
            opens += 1
            connected = true
            return true
        }
        let queue = { (id: UInt32, _: String, _: String, _: String) -> Bool in
            guard connected else { return false }
            queuedIDs.append(id)
            if failNextSend { return false }
            return true
        }

        var done1 = 0
        let first = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { cancelled.append($0) }) {
            done1 += 1
        }
        XCTAssertEqual(opens, 1)
        XCTAssertEqual(done1, 1)
        XCTAssertEqual(waiting.count, 0)
        XCTAssertTrue(connected)
        first.cancel()
        XCTAssertTrue(cancelled.isEmpty)

        failNextSend = false
        var done2 = 0
        let second = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { cancelled.append($0) }) {
            done2 += 1
        }
        XCTAssertEqual(opens, 1)
        XCTAssertEqual(done2, 0)
        XCTAssertEqual(waiting.count, 1)
        second.cancel()
        second.cancel()
        XCTAssertEqual(cancelled, [queuedIDs[1]])
    }

    func testFailedReconnectRetriesOnNextRequest() {
        let waiting = HostReplies<Void>()
        var allowConnect = false
        var connected = false
        var connectCalls = 0
        var opens = 0
        var lastID: UInt32 = 0

        let connect = { () -> Bool in
            connectCalls += 1
            if connected { return true }
            guard allowConnect else { return false }
            opens += 1
            connected = true
            return true
        }
        let queue = { (id: UInt32, _: String, _: String, _: String) -> Bool in
            guard connected else { return false }
            lastID = id
            return true
        }

        var done1 = 0
        let first = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done1 += 1
        }
        XCTAssertEqual(connectCalls, 1)
        XCTAssertEqual(opens, 0)
        XCTAssertEqual(done1, 1)
        XCTAssertEqual(waiting.count, 0)
        first.cancel()

        allowConnect = true
        var done2 = 0
        _ = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done2 += 1
        }
        XCTAssertEqual(connectCalls, 2)
        XCTAssertEqual(opens, 1)
        XCTAssertEqual(done2, 0)
        waiting.answer(lastID, ())
        XCTAssertEqual(done2, 1)
    }

    func testActiveJobLossAnswersOnceAndReconnects() {
        let waiting = HostReplies<Void>()
        var connected = false
        var opens = 0
        var active: [UInt32] = []

        let connect = { () -> Bool in
            if connected { return true }
            opens += 1
            connected = true
            return true
        }
        let queue = { (id: UInt32, _: String, _: String, _: String) -> Bool in
            guard connected else { return false }
            active.append(id)
            return true
        }

        var done1 = 0
        _ = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done1 += 1
        }
        connected = false
        let lost = active
        active.removeAll()
        for id in lost { waiting.answer(id, ()) }
        XCTAssertEqual(done1, 1)
        XCTAssertEqual(waiting.count, 0)

        var done2 = 0
        _ = HostThumbnails.create(uri: uri, mimeType: mimeType, flavor: flavor, waiting: waiting, connect: connect, queue: queue, cancel: { _ in }) {
            done2 += 1
        }
        XCTAssertEqual(opens, 2)
        XCTAssertEqual(active.count, 1)
        waiting.answer(active[0], ())
        XCTAssertEqual(done2, 1)
    }
}

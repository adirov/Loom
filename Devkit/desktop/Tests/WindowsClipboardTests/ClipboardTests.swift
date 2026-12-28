import Foundation
import XCTest
@testable import WindowsClipboard

final class FakeOwner: ClipboardOwner {
    var sequence: UInt32 = 0
    var offers: [Format: [UInt8]] = [:]
    var order: [Format]?
    var formats: [Format] { order ?? Array(offers.keys) }
    private(set) var published: [Format] = []
    var contention = 0
    var busyUntil = 0.0
    var opens = 0
    var closes = 0
    var reads = 0, asked: [Format] = []
    var reportedSize: Int?
    var fail: Format?
    var onOpen: (() -> Void)?
    var onRead: (() -> Void)?

    func open(writing: Bool) -> Bool {
        opens += 1
        onOpen?()
        return opens > contention && ProcessInfo.processInfo.systemUptime >= busyUntil
    }

    func close() -> Bool {
        closes += 1
        return true
    }

    func empty() -> Bool {
        sequence &+= 1
        offers = [:]
        published = []
        return true
    }

    func size(_ format: Format) -> Int { asked.append(format); return offers[format].map { reportedSize ?? $0.count } ?? 0 }

    func read(_ format: Format, size: Int, count: Int) -> [UInt8]? {
        reads += 1
        onRead?()
        guard let bytes = offers[format], bytes.count == size else { return nil }
        return Array(bytes.prefix(count))
    }

    func publish(_ format: Format, bytes: [UInt8]) -> Bool {
        guard fail != format else { return false }
        offers[format] = bytes
        published.append(format)
        return true
    }
}

final class ClipboardTests: XCTestCase {
    func testUnicodeAndContention() throws {
        let owner = FakeOwner(), value = "Grüße 👩🏾‍💻\nمرحبا 你好"
        let wire = try XCTUnwrap(value.replacingOccurrences(of: "\n", with: "\r\n").data(using: .utf16LittleEndian))
        owner.contention = 2
        let board = Clipboard(owner)
        XCTAssertTrue(board.copy(value))
        XCTAssertEqual(owner.opens, 3)
        XCTAssertEqual(owner.closes, 1)
        XCTAssertEqual(board.changeCount, 1)
        XCTAssertEqual(board.read(.text), Array(wire) + [0, 0])
        XCTAssertFalse(board.copy("truncate\0here"))
        owner.contention = .max
        XCTAssertFalse(board.copy("busy"))
        XCTAssertEqual(owner.closes, 2)
        owner.contention = 0
        XCTAssertEqual(board.read(.text), Array(wire) + [0, 0])
    }

    func testACopyWaitsForAProgramThatReadsTheClipboard() throws {
        let owner = FakeOwner(), board = Clipboard(owner)
        XCTAssertTrue(board.copy("old"))
        XCTAssertTrue(board.publish([]))
        owner.busyUntil = ProcessInfo.processInfo.systemUptime + 0.05
        XCTAssertTrue(board.copy("new"))
        let bytes = try XCTUnwrap(owner.offers[.text])
        owner.busyUntil = ProcessInfo.processInfo.systemUptime + 0.05
        XCTAssertEqual(board.read(.text), bytes)
        let start = ProcessInfo.processInfo.systemUptime
        owner.busyUntil = .infinity
        XCTAssertFalse(board.copy("stuck"))
        XCTAssertLessThan(ProcessInfo.processInfo.systemUptime - start, 1)
        owner.busyUntil = 0
        XCTAssertEqual(board.read(.text), bytes)
    }

    func testUnicodeTextNormalizesCRAndLF() throws {
        let owner = FakeOwner()
        let board = Clipboard(owner)
        XCTAssertTrue(board.copy("A\rB\r\nC\nD\r\r\n🌍\r"))
        let expected = "A\r\nB\r\nC\r\nD\r\n\r\n🌍\r\n"
        let wire = try XCTUnwrap(expected.data(using: .utf16LittleEndian))
        XCTAssertEqual(board.read(.text), Array(wire) + [0, 0])
    }

    func testOversizedAndShortReadsAreRejected() {
        let owner = FakeOwner(), board = Clipboard(owner)
        owner.offers[.text] = [0x41, 0, 0, 0]
        owner.reportedSize = Int.max
        XCTAssertNil(board.read(.text))
        XCTAssertEqual(owner.reads, 0)
        owner.reportedSize = 2
        XCTAssertNil(board.read(.text))
        (owner.order, owner.asked) = ([.deviceBitmap, .bitmap, .bitmapV5], [])
        XCTAssertTrue(board.read(.bitmapV5) == nil && owner.asked == [], "Merely asking for a CF_DIBV5 that Windows makes shifts the CF_DIB read afterwards: \(owner.asked)")
    }

    func testCancellationAndLostOwnership() {
        let owner = FakeOwner()
        var cancel = true
        let board = Clipboard(owner, cancelled: { cancel })
        XCTAssertFalse(board.copy("cancel"))
        XCTAssertEqual(owner.opens, 0)
        cancel = false
        XCTAssertTrue(board.copy("live"))
        owner.onRead = { cancel = true }
        XCTAssertNil(board.read(.text))
        cancel = false
        owner.onRead = { [weak owner] in owner?.sequence &+= 1 }
        XCTAssertNil(board.read(.text))
        XCTAssertEqual(owner.opens, owner.closes)
    }
}

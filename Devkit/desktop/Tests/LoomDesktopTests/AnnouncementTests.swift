@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class AnnouncementTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 100, height: 60) }

    private func screen() throws -> Screen { try make("Text(\"Chat\")") }

    func testEachAnnouncementIsALiveTextOfItsOwnForTwoSeconds() throws {
        let screen = try screen()
        var announcements = Announcements()
        XCTAssertNil(announcements.nodes(at: 0, on: screen).next)
        announcements.add("")
        announcements.add("Ann")
        let first = announcements.nodes(at: 5, on: screen)
        XCTAssertEqual(first.nodes.map(\.label), ["Ann"])
        XCTAssertTrue(first.nodes.allSatisfy { $0.speaks && $0.role == .text && $0.allowed.isEmpty })
        XCTAssertEqual(first.next, 7)
        announcements.add("Ann")
        let both = announcements.nodes(at: 6, on: screen)
        XCTAssertEqual(both.nodes.map(\.label), ["Ann", "Ann"])
        XCTAssertEqual(Set(both.nodes.map(\.part)).count, 2)
        XCTAssertEqual(both.nodes.first?.part, first.nodes.first?.part)
        XCTAssertEqual(both.next, 7)
        XCTAssertEqual(announcements.nodes(at: 7, on: screen).nodes.count, 1)
        XCTAssertEqual(announcements.nodes(at: 8, on: screen).nodes.count, 0)
    }

    func testAnnouncementsTrimAndRejectInvalidText() throws {
        let screen = try screen()
        var announcements = Announcements()
        announcements.add("  Message sent \n")
        announcements.add("   \t\r\n")
        announcements.add("bad\0text")
        announcements.add(String(repeating: "a", count: 1025))
        announcements.add(String(repeating: "a", count: 1024))
        XCTAssertEqual(announcements.nodes(at: 0, on: screen).nodes.map(\.label), ["Message sent", String(repeating: "a", count: 1024)])
    }

    func testOnlyTheNewestAreKept() throws {
        let screen = try screen()
        var announcements = Announcements()
        for i in 0..<20 { announcements.add("\(i)") }
        XCTAssertEqual(announcements.nodes(at: 0, on: screen).nodes.map(\.label), (12..<20).map { "\($0)" })
        announcements.clear()
        XCTAssertEqual(announcements.nodes(at: 0, on: screen).nodes.count, 0)
    }

    func testAFrameWithoutATreeUpdateKeepsAnnouncementsForAScreenReader() throws {
        let screen = try screen(), host = TestRenderWindow()
        for (screenReader, kept) in [(true, ["Kept"]), (false, [])] {
            host.perform { host.announcements.add("Kept"); XCTAssertNil(screen.describe(at: 0, screenReader: screenReader)) }
            XCTAssertEqual(host.announcements.nodes(at: 0, on: screen).nodes.map(\.label), kept)
        }
    }

    func testAnAnnouncementGoesToTheActiveWindow() throws {
        let windows = Desktop.windows, known = Screen.isWindowActive
        defer {
            (Desktop.windows, Screen.isWindowActive) = (windows, known)
            Desktop.main.announcements.clear()
        }
        let screen = try screen(), other = HostWindow(id: 77)
        Desktop.windows[77] = other
        Screen.isWindowActive = { Desktop.window === other }
        Desktop.announce("New message")
        XCTAssertEqual(other.announcements.nodes(at: 0, on: screen).nodes.map(\.label), ["New message"])
        Screen.isWindowActive = { false }
        Desktop.announce("Sent")
        XCTAssertEqual(Desktop.main.announcements.nodes(at: 0, on: screen).nodes.map(\.label), ["Sent"])
    }
}

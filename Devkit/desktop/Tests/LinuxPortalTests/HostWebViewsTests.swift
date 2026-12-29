import Foundation
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebViewsTests: XCTestCase {
    private func channelLiteral(for messageName: String, file: StaticString = #filePath, line: UInt = #line) throws -> String {
        let views = HostWebViews(helper: "helper", folder: "")
        let setup = PlatformWebViewSetup(messageName: messageName, store: .ephemeral)
        let options = views.options(setup)
        XCTAssertEqual(options["message"] as? String, messageName, file: file, line: line)
        let scripts = try XCTUnwrap(options["scripts"] as? [[String: Any]], file: file, line: line)
        let source = try XCTUnwrap(scripts.first?["source"] as? String, file: file, line: line)
        let prefix = "const channel = window.webkit.messageHandlers["
        let suffix = "];\n    if (!channel) return;"
        let start = try XCTUnwrap(source.range(of: prefix), "missing channel prefix", file: file, line: line)
        let end = try XCTUnwrap(source.range(of: suffix, range: start.upperBound..<source.endIndex), "missing channel suffix", file: file, line: line)
        return String(source[start.upperBound..<end.lowerBound])
    }

    func testOptionsEscapesMessageNameInKeyScript() throws {
        XCTAssertEqual(try channelLiteral(for: "foo\"bar\\baz"), "\"foo\\\"bar\\\\baz\"")
        XCTAssertEqual(try channelLiteral(for: "foo\nbar"), "\"foo\\nbar\"")
    }
}

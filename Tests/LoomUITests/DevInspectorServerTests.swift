#if DEBUG
import LoomTools
import XCTest

final class DevInspectorServerTests: XCTestCase {
    func testRejectedPathLeavesExistingFilesAlone() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }
        let socket = directory.appendingPathComponent("test.sock")
        let info = directory.appendingPathComponent("info.json")
        let bytes = Data([1, 2, 3])
        try bytes.write(to: socket)
        try bytes.write(to: info)
        for suffix in ["\0suffix", String(repeating: "a", count: 120)] {
            let server = DevInspectorServer(socketPath: socket.path + suffix, infoURL: info) { _, _ in }
            XCTAssertThrowsError(try server.start())
            server.stop()
            XCTAssertEqual(try Data(contentsOf: socket), bytes)
            XCTAssertEqual(try Data(contentsOf: info), bytes)
        }
    }
}
#endif

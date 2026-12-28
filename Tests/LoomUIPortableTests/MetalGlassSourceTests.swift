import XCTest
@testable import LoomUI

final class MetalGlassSourceTests: XCTestCase {
    static func source(_ name: String) throws -> String {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: root.appendingPathComponent("Sources/LoomUI/Shaders/\(name).metal"), encoding: .utf8)
    }

    func testGlassAndPyramidEntryPoints() throws {
        let program = try Self.source("LoomMetalGlass"), pyramid = try Self.source("LoomMetalGlassPyramid")
        for name in ["glass_frag", "glass_frag_sdf", "gc_vibrant_frag", "loom_glass_diff_frag"] {
            XCTAssertTrue(program.contains("fragment half4 " + name + "(") || program.contains("fragment float4 " + name + "("), name)
        }
        for name in ["lg_capture", "lg_copy_blur", "lg_downsample"] {
            XCTAssertTrue(pyramid.contains("kernel void " + name + "("), name)
        }
    }
}

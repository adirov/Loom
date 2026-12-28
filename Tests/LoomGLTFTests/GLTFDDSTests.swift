import Foundation
import Loom3D
import LoomUI
import LoomWireBytes
import XCTest
@testable import LoomGLTF

final class GLTFDDSTests: XCTestCase {
    private let ddsName = "MSFT_texture_dds"

    private func file(_ payload: [UInt8], code: String = "DXT1", dxgi: UInt32? = nil, width: UInt32 = 4, height: UInt32 = 4, levels: UInt32 = 1) -> Data {
        var words = [UInt32](repeating: 0, count: 32)
        words[0] = 0x20534444
        words[1] = 124
        words[2] = levels > 1 ? 0xA1007 : 0x81007
        words[3] = height
        words[4] = width
        words[5] = UInt32(payload.count)
        words[7] = levels
        words[19] = 32
        words[20] = 4
        words[21] = (dxgi == nil ? code : "DX10").utf8.reversed().reduce(0) { $0 << 8 | UInt32($1) }
        words[27] = levels > 1 ? 0x401008 : 0x1000
        if let dxgi { words += [dxgi, 3, 0, 1, 0] }
        var data = Data()
        for word in words { LoomWireBytes.append(word, to: &data) }
        data.append(contentsOf: payload)
        return data
    }

    private func model(_ dds: Data) -> GLTFWriter {
        var writer = GLTFWriter()
        let p = writer.floats([0, 0, 0, 1, 0, 0, 0, 1, 0], type: "VEC3", minMax: true)
        let uv = writer.floats([0, 0, 1, 0, 0, 1], type: "VEC2")
        writer.meshes = [["primitives": [["attributes": ["POSITION": p, "TEXCOORD_0": uv], "material": 0]]]]
        writer.nodes = [["mesh": 0]]
        writer.sceneNodes = [0]
        writer.extensionsUsed = [ddsName]
        let view = writer.view(dds)
        writer.images = [["bufferView": view, "mimeType": "image/vnd-ms.dds"]]
        writer.textures = [["extensions": [ddsName: ["source": 0]]]]
        writer.materials = [["pbrMetallicRoughness": ["baseColorTexture": ["index": 0]]]]
        return writer
    }

    func testOnlyTextureOfModelIsDDS() throws {
        let block: [UInt8] = [0, 248, 31, 0, 228, 228, 228, 228]
        let payload = try GLTFImporter.payload(from: model(file(block)).glb())
        XCTAssertEqual(payload.materials.first?.texture, 0)
        let decoded = try XCTUnwrap(payload.textures.first)
        XCTAssertEqual([decoded.width, decoded.height], [4, 4])
        XCTAssertEqual(Array(decoded.pixels.prefix(16)), [255, 0, 0, 255, 0, 0, 255, 255, 170, 0, 85, 255, 85, 0, 170, 255])
    }

    func testTwoChannelNormalMapsGetTheirHeight() throws {
        func half(_ value: UInt8) -> [UInt8] { [value, value, 0, 0, 0, 0, 0, 0] }
        var writer = model(file(half(204) + half(128), code: "ATI2"))
        writer.materials = [["normalTexture": ["index": 0]]]
        let payload = try GLTFImporter.payload(from: writer.glb())
        XCTAssertEqual(payload.materials[0].normalTexture, 0)
        XCTAssertEqual(Array(payload.textures[0].pixels.prefix(4)), [204, 128, 229, 255])
        writer.materials = [["pbrMetallicRoughness": ["baseColorTexture": ["index": 0]]]]
        XCTAssertEqual(Array(try GLTFImporter.payload(from: writer.glb()).textures[0].pixels.prefix(4)), [204, 128, 0, 255])
    }

    private let blue: [UInt8] = [31, 0, 0, 0, 0, 0, 0, 0]

    func testPNGSourceStillWinsAndDataURIsCanSupplyMetalAndRoughness() throws {
        let dds = file(blue)
        var writer = model(dds)
        let png = try XCTUnwrap(LoomPortablePNG.encodeRGBA(width: 1, height: 1, pixels: [0, 255, 0, 255]))
        writer.images = [["uri": "data:image/vnd-ms.dds;base64," + dds.base64EncodedString()],
                         ["uri": "data:image/png;base64," + Data(png).base64EncodedString()]]
        writer.textures[0]["source"] = 1
        writer.textures.append(["extensions": [ddsName: ["source": 0]]])
        writer.materials = [["pbrMetallicRoughness": ["baseColorTexture": ["index": 0], "metallicRoughnessTexture": ["index": 1]]]]
        let payload = try GLTFImporter.payload(from: writer.gltf())
        XCTAssertEqual(payload.textures.first?.pixels, Data([0, 255, 0, 255]))
        let material = try XCTUnwrap(payload.materials.first)
        XCTAssertEqual([material.metalness, material.roughness], [1, 1])
        XCTAssertEqual(material.finishTexture, 1)
        XCTAssertEqual(payload.textures.last?.pixels.prefix(4), Data([255, 0, 255, 255]))
    }
}

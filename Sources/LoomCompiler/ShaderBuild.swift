import Foundation
import LoomCore

public enum LoomShaderBuild {
    public struct Failure: Error, CustomStringConvertible {
        public let description: String
    }

    public static func embedLibrary(_ doc: inout Document, file: String) throws {
        let shaders = LoomShaderCode.shaders(in: doc.meta)
        guard !shaders.isEmpty else { return }
        var data = try LoomShaderCode.metal(shaders, file: file, build: true)
        guard data.popLast() == 1 else { throw Failure(description: String(decoding: data, as: UTF8.self)) }
        doc.meta["shaderLibrary"] = .string(Data(data).base64EncodedString())
    }
}

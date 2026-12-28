import Foundation
import LoomCore

public enum LoomModules {
    public static func fileResolver(root: URL, fallback: LoomModuleResolver? = nil, validate: ((URL, Data) throws -> Void)? = nil) -> LoomModuleResolver {
        fileResolver(root: root, fallback: fallback, useLocal: { _ in true }, validate: validate)
    }

    static func isBinaryAsset(_ file: URL) -> Bool {
        ["ase", "aseprite"].contains(file.pathExtension.lowercased())
    }

    static func fileResolver(root: URL, fallback: LoomModuleResolver?, useLocal: @escaping (String) -> Bool, validate: ((URL, Data) throws -> Void)?) -> LoomModuleResolver {
        let root = root.resolvedFile
        let prefix = root.path.hasSuffix("/") ? root.path : root.path + "/"
        return { path, importer in
            let base: URL
            if let importer {
                let source = URL(fileURLWithPath: importer).resolvedFile
                guard (importer as NSString).isAbsolutePath, source.path.hasPrefix(prefix) else { throw LoomOverrideError("module importer leaves the source directory") }
                base = source.deletingLastPathComponent()
            } else {
                base = root
            }
            let file = base.appendingPathComponent(path).resolvedFile
            guard file.path.hasPrefix(prefix) else { throw LoomOverrideError("module path leaves the source directory") }
            let info: URLResourceValues
            do {
                info = try file.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey])
            } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
                guard let fallback, file.pathExtension.lowercased() == "loom" else { throw error }
                let relative = String(file.path.dropFirst(prefix.count))
                return LoomModuleSource(id: file.path, text: try fallback(relative, nil).text)
            }
            guard info.isRegularFile == true, let size = info.fileSize, size <= 1_048_576 else {
                throw LoomOverrideError("module must be a regular file of at most 1 MiB")
            }
            let bytes = try Data(contentsOf: file)
            guard bytes.count <= 1_048_576 else {
                throw LoomOverrideError("module must be at most 1 MiB")
            }
            let binary = isBinaryAsset(file)
            guard let text = binary ? "" : String(data: bytes, encoding: .utf8) else {
                throw LoomOverrideError("module must be UTF-8 and at most 1 MiB")
            }
            try validate?(file, bytes)
            let relative = String(file.path.dropFirst(prefix.count))
            if !useLocal(relative) {
                guard let fallback else { throw LoomOverrideError("no baseline module for \(relative)") }
                let baseline = try fallback(relative, nil)
                return LoomModuleSource(id: file.path, text: baseline.text, bytes: baseline.bytes)
            }
            return LoomModuleSource(id: file.path, text: text, bytes: binary ? Array(bytes) : nil)
        }
    }
}

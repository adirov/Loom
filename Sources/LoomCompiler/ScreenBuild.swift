import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

public enum LoomScreenBuild {
    public struct Failure: Error, CustomStringConvertible {
        public let description: String
    }

    public struct Input: Codable, Equatable {
        public let path: String
        public let size: Int
        public let hash: String

        init(path: String, text: String?) {
            self.path = path
            self.size = text?.utf8.count ?? -1
            self.hash = text.map { LoomScreenBuild.digest($0) } ?? ""
        }
    }

    public struct Compiled {
        public let binary: Data?
        public let inputs: [Input]
        public var preludeFamilies: [String] = []
        public var header: LoomScreenHeader?
    }

    public static func moduleRoot(from folder: URL) -> URL {
        var root = folder
        while root.lastPathComponent != "Loom" {
            let parent = root.deletingLastPathComponent()
            guard !parent.path.isEmpty, parent.pathComponents.count < root.pathComponents.count else { return folder }
            root = parent
        }
        return root
    }

    public static func moduleFile(_ path: String, importedBy importer: String?, root: URL) -> URL {
        let folder = importer.map { URL(fileURLWithPath: $0).standardizedFile.deletingLastPathComponent() } ?? root
        return folder.appendingPathComponent(path).standardizedFile
    }

    @_spi(LoomDesktop) public static func sourceFile(_ url: URL, followingLinks: Bool = true) -> URL { followingLinks ? url.resolvedFile : url.standardizedFile }

    public static func moduleFiles(root: URL) -> LoomModuleResolver {
        let root = root.resolvedFile
        let components = root.pathComponents
        func contains(_ file: URL) -> Bool {
            let path = file.pathComponents
            return path.count > components.count && path.starts(with: components)
        }
        return { path, importer in
            if let importer, !contains(URL(fileURLWithPath: importer).standardizedFile) { throw Failure(description: "module importer leaves the source directory") }
            let file = moduleFile(path, importedBy: importer, root: root).resolvedFile
            guard contains(file) else { throw Failure(description: "module path leaves the source directory") }
            guard let info = try? file.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]) else { throw Failure(description: "module file not found or unreadable") }
            guard info.isRegularFile == true, let size = info.fileSize, size <= 1_048_576 else {
                throw Failure(description: "module must be a regular file of at most 1 MiB")
            }
            guard let bytes = try? Data(contentsOf: file) else { throw Failure(description: "module file not found or unreadable") }
            guard bytes.count <= 1_048_576, let text = String(data: bytes, encoding: .utf8) else {
                throw Failure(description: "module must be UTF-8 and at most 1 MiB")
            }
            return LoomModuleSource(id: file.path, text: text)
        }
    }

    public static func isCompiled(_ name: String) -> Bool {
        name.hasSuffix(".loom") && !name.hasSuffix(".test.loom") && !name.hasSuffix(".mock.loom")
    }

    public static func digest(_ text: String) -> String {
        String(decoding: (try? loom_screen_inputs(0, text, text.utf8.count).bytes()) ?? [], as: UTF8.self)
    }

    public static func identity(tool: URL, prelude: String?) -> String {
        let path = tool.resolvedFile.path
        let attributes = try? FileManager.default.attributesOfItem(atPath: path)
        let size = (attributes?[.size] as? NSNumber)?.int64Value ?? -1
        let modified = (attributes?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0
        let modules = LoomBuiltinModules.hostSource
        return "\(path):\(size):\(modified):\(prelude.map(digest) ?? "-")" + (modules.isEmpty ? "" : ":" + digest(modules))
    }

    private struct Reply: Decodable {
        let error: String?
        let inputs: [Input]?, families: [String]?, header: LoomScreenHeader?
        let errors: [String]?, compiled: [String]?, sources: Int?, screens: [LoomScreenHeader]?
    }

    private static func build(_ request: [String: String], prepare: () throws -> (String, LoomLibraries)) throws -> (Reply, Data?) {
        let input = Array(try JSONEncoder().encode(request))
        var registry: LoomLibraries?
        let bytes = try withoutActuallyEscaping(prepare) { prepare in
            try CompilerReply.run(input, fixture: { bytes in
                do {
                    if bytes.isEmpty {
                        let (text, libraries) = try prepare()
                        registry = libraries
                        let names = LoomBuiltinModules.hostNames
                        let host = Dictionary(uniqueKeysWithValues: names.compactMap { name in LoomBuiltinModules.text(name).map { (name, $0) } })
                        return Array(try JSONSerialization.data(withJSONObject: ["prelude": text, "libraries": LoomCompiler.declarations(libraries), "host": host]))
                    }
                    let document = try Document(data: Data(bytes), limits: .bundled)
                    return Array((registry?.violation(document, trust: .app) ?? "").utf8)
                } catch {
                    if bytes.isEmpty { return try? Array(JSONEncoder().encode(["error": String(describing: error)])) }
                    return Array("does not decode with the bundled limits (maxDepth \(DecodeLimits.bundled.maxDepth)): \(error)".utf8)
                }
            }, build: true)
        }
        guard let split = bytes.firstIndex(of: 10) else { throw LoomBridgeError.failed }
        let reply = try JSONDecoder().decode(Reply.self, from: Data(bytes[..<split]))
        if let error = reply.error { throw Failure(description: error) }
        let data = bytes[(split + 1)...]
        return (reply, data.isEmpty ? nil : Data(data))
    }

    public static func compile(file: URL, prelude: LoomCompiler.PreparedPrelude, libraries: LoomLibraries) throws -> Compiled {
        let (reply, bytes) = try build(["file": file.path]) { (prelude.text, libraries) }
        guard let inputs = reply.inputs, let families = reply.families else { throw LoomBridgeError.failed }
        return Compiled(binary: bytes, inputs: inputs, preludeFamilies: families, header: reply.header)
    }

    public static func binary(at url: URL, profile: LoomHostProfile) throws -> Data {
        guard url.pathExtension == "loomb" else { return try Data(contentsOf: url) }
        let file = url.deletingPathExtension().appendingPathExtension("loom")
        let prelude = try LoomCompiler.PreparedPrelude(profile.prelude ?? "")
        guard let binary = try compile(file: file, prelude: prelude, libraries: profile.libraries()).binary else {
            throw Failure(description: "\(file.path): error: a module has no bytecode")
        }
        return binary
    }

    static func cacheInputs(_ inputs: [Input]) -> [Input] {
        do {
            let bytes = Array(try JSONEncoder().encode(inputs))
            return try JSONDecoder().decode([Input].self, from: Data(loom_screen_inputs(1, bytes, bytes.count).bytes()))
        } catch { return [] }
    }

    public struct FolderResult {
        public var ok = true
        public var compiled: [String] = []
        public var sources = 0
        public var screens: [LoomScreenHeader] = []
    }

    public static func buildFolder(source: URL, output: URL, cache: URL, identity: String, prelude text: String, libraries: () -> LoomLibraries, log: (String) -> Void) -> FolderResult {
        folder(source, output, cache, identity, text, log) { ("", libraries()) }
    }

    public static func buildFolder(source: URL, output: URL, cache: URL, identity: String, prelude: () throws -> LoomCompiler.PreparedPrelude, libraries: () -> LoomLibraries, log: (String) -> Void) -> FolderResult {
        folder(source, output, cache, identity, nil, log) { (try prelude().text, libraries()) }
    }

    private static func folder(_ source: URL, _ output: URL, _ cache: URL, _ identity: String, _ text: String?, _ log: (String) -> Void,
                               _ prepare: () throws -> (String, LoomLibraries)) -> FolderResult {
        do {
            var request = ["source": source.path, "output": output.path, "cache": cache.path, "identity": identity]
            request["prelude"] = text
            let (reply, _) = try build(request, prepare: prepare)
            guard let errors = reply.errors, let compiled = reply.compiled, let sources = reply.sources, let screens = reply.screens else { throw LoomBridgeError.failed }
            errors.forEach(log)
            return FolderResult(ok: errors.isEmpty, compiled: compiled, sources: sources, screens: screens)
        } catch {
            log(String(describing: error))
            return FolderResult(ok: false)
        }
    }
}

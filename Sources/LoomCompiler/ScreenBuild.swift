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
        var hash: UInt64 = 0xcbf29ce484222325
        for byte in text.utf8 {
            hash ^= UInt64(byte)
            hash = hash &* 0x100000001b3
        }
        return String(hash, radix: 16)
    }

    public static func identity(tool: URL, prelude: String?) -> String {
        let path = tool.resolvedFile.path
        let attributes = try? FileManager.default.attributesOfItem(atPath: path)
        let size = (attributes?[.size] as? NSNumber)?.int64Value ?? -1
        let modified = (attributes?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0
        let modules = LoomBuiltinModules.hostSource
        return "\(path):\(size):\(modified):\(prelude.map(digest) ?? "-")" + (modules.isEmpty ? "" : ":" + digest(modules))
    }

    public static func compile(file: URL, prelude: LoomCompiler.PreparedPrelude, libraries: LoomLibraries) throws -> Compiled {
        try compile(file: file, prelude: prelude, libraries: libraries, moduleParseCache: nil)
    }

    private static func compile(file: URL, prelude: LoomCompiler.PreparedPrelude, libraries: LoomLibraries, moduleParseCache: ModuleParseCache?) throws -> Compiled {
        let source: String
        do {
            source = try String(contentsOf: file, encoding: .utf8)
        } catch {
            throw Failure(description: "\(file.path): error: \(error.localizedDescription)")
        }
        let input = file.resolvedFile
        let base = input.deletingLastPathComponent()
        let files = moduleFiles(root: moduleRoot(from: base))
        let svg = LoomSVG.fileResolver(base: base)
        var inputs = [Input(path: input.path, text: source)]
        var families: [String] = []
        let modules: LoomModuleResolver = { path, importer in
            let module = try files(path, importer)
            inputs.append(Input(path: module.id, text: module.text))
            return module
        }
        let resources: (String) -> String? = { name in
            let text = svg(name)
            inputs.append(Input(path: base.appendingPathComponent(name).path, text: text))
            return text
        }
        var document: Document
        do {
            document = try LoomCompiler.compileForBuild(source, prelude: prelude, libraries: libraries, resources: resources, modules: modules, sourceID: input.path, moduleParseCache: moduleParseCache, usedFamilies: { families = $0 })
        } catch let error as CompileError where error.isViewlessModule {
            return Compiled(binary: nil, inputs: inputs, preludeFamilies: families)
        } catch let error as CompileError {
            throw Failure(description: "\(error.file ?? file.path):\(error.line):\(error.column): error: \(error.message)")
        } catch {
            throw Failure(description: "\(file.path): error: \(error)")
        }
        #if os(macOS) && !LOOM_WITHOUT_METAL
        do {
            try LoomShaderBuild.embedLibrary(&document, file: file.path)
        } catch {
            throw Failure(description: "\(file.path): error: \(error)")
        }
        #endif
        let data = document.encoded()
        do {
            _ = try Document(data: data, limits: .bundled)
        } catch {
            throw Failure(description: "\(file.path): error: does not decode with the bundled limits (maxDepth \(DecodeLimits.bundled.maxDepth)): \(error)")
        }
        return Compiled(binary: data, inputs: inputs, preludeFamilies: families,
                        header: LoomScreenHeader(id: file.deletingPathExtension().lastPathComponent, meta: document.meta))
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

    private struct Record: Codable {
        let inputs: [Input]
        let module: Bool
        let header: LoomScreenHeader?
    }

    static func cacheInputs(_ inputs: [Input]) -> [Input] {
        guard inputs.count > 2 else { return inputs }
        var byPath: [Data: Input] = [:]
        return inputs.filter { input in
            byPath.updateValue(input, forKey: Data(input.path.utf8)) != input
        }
    }

    private struct InputValidator {
        private var verifiedBytes: [String: Data] = [:]
        let prelude: [String: Input]

        init(prelude: [String: Input]) {
            self.prelude = prelude
        }

        mutating func matches(_ record: Record) -> Bool {
            for (index, input) in record.inputs.enumerated() {
                if input.path.hasPrefix(LoomScreenBuild.preludeInputPrefix) {
                    guard prelude[input.path] == input else { return false }
                    continue
                }
                let text = try? String(contentsOf: URL(fileURLWithPath: input.path, isDirectory: false), encoding: .utf8)
                guard let text else {
                    if Input(path: input.path, text: nil) != input { return false }
                    continue
                }
                guard text.utf8.count == input.size else { return false }
                let shareable = index > 0 && (4 * 1024...128 * 1024).contains(input.size)
                if shareable, let previous = verifiedBytes[input.hash], previous == Data(text.utf8) { continue }
                guard digest(text) == input.hash else { return false }
                if shareable && verifiedBytes.count < 4 { verifiedBytes[input.hash] = Data(text.utf8) }
            }
            return true
        }
    }

    public struct FolderResult {
        public var ok = true
        public var compiled: [String] = []
        public var sources = 0
        public var screens: [LoomScreenHeader] = []
    }

    static let preludeInputPrefix = "prelude:"

    static func preludeInputs(_ bundle: LoomPreludeBundle) -> [String: Input] {
        var inputs = [preludeInputPrefix: Input(path: preludeInputPrefix, text: bundle.core)]
        for family in bundle.families {
            inputs[preludeInputPrefix + family.name] = Input(path: preludeInputPrefix + family.name, text: family.text)
        }
        return inputs
    }

    public static func buildFolder(source: URL, output: URL, cache: URL, identity: String, prelude text: String, libraries: () -> LoomLibraries, log: (String) -> Void) -> FolderResult {
        guard let bundle = LoomPreludeBundle(text) else {
            return buildFolder(source: source, output: output, cache: cache, identity: identity + ":" + digest(text), prelude: { try LoomCompiler.PreparedPrelude(text) }, libraries: libraries, log: log)
        }
        return buildFolder(source: source, output: output, cache: cache, identity: identity + ":families", prelude: { try LoomCompiler.PreparedPrelude(bundle) }, preludeInputs: preludeInputs(bundle), libraries: libraries, log: log)
    }

    public static func buildFolder(source: URL, output: URL, cache: URL, identity: String, prelude: () throws -> LoomCompiler.PreparedPrelude, libraries: () -> LoomLibraries, log: (String) -> Void) -> FolderResult {
        buildFolder(source: source, output: output, cache: cache, identity: identity, prelude: prelude, preludeInputs: [:], libraries: libraries, log: log)
    }

    private static func overlapsSource(_ source: URL, with destination: URL, manager: FileManager) throws -> Bool {
        func overlaps(_ lhs: URL, _ rhs: URL) -> Bool {
            let a = lhs.pathComponents, b = rhs.pathComponents
            let equal: (String, String) -> Bool = { $0.utf8.elementsEqual($1.utf8) }
            return a.starts(with: b, by: equal) || b.starts(with: a, by: equal)
        }
        let folder = source.linkedFile, target = destination.linkedFile
        if overlaps(source.standardizedFile, destination.standardizedFile) || overlaps(folder, target) { return true }
        var existing = target
        var isDirectory: ObjCBool = false
        while !manager.fileExists(atPath: existing.path, isDirectory: &isDirectory) {
            let parent = existing.deletingLastPathComponent()
            guard parent != existing else { return false }
            existing = parent
        }
        var relationship = FileManager.URLRelationship.other
        try manager.getRelationship(&relationship, ofDirectoryAt: folder, toItemAt: existing)
        if relationship != .other { return true }
        guard existing == target, isDirectory.boolValue else { return false }
        try manager.getRelationship(&relationship, ofDirectoryAt: target, toItemAt: folder)
        return relationship != .other
    }

    private static func buildFolder(source: URL, output: URL, cache: URL, identity: String, prelude: () throws -> LoomCompiler.PreparedPrelude, preludeInputs: [String: Input], libraries: () -> LoomLibraries, log: (String) -> Void) -> FolderResult {
        var result = FolderResult()
        let manager = FileManager.default
        let names: [String]
        do {
            for destination in [output, cache] {
                guard try !overlapsSource(source, with: destination, manager: manager) else {
                    log("\(destination.path): error: build output and cache paths must not overlap the source folder")
                    result.ok = false
                    return result
                }
            }
            names = try manager.contentsOfDirectory(atPath: source.path).filter { !$0.hasPrefix(".") && !$0.hasSuffix(".loomb") }.sorted()
        } catch {
            log("\(source.path): error: \(error.localizedDescription)")
            result.ok = false
            return result
        }
        let identityURL = cache.appendingPathComponent("identity", isDirectory: false)
        if (try? String(contentsOf: identityURL, encoding: .utf8)) != identity {
            try? manager.removeItem(at: cache)
        }
        do {
            try? manager.removeItem(at: output)
            try manager.createDirectory(at: output, withIntermediateDirectories: true)
            try manager.createDirectory(at: cache, withIntermediateDirectories: true)
            try identity.write(to: identityURL, atomically: true, encoding: .utf8)
            for name in names {
                try manager.copyItem(at: source.appendingPathComponent(name), to: output.appendingPathComponent(name))
            }
        } catch {
            log("\(output.path): error: \(error.localizedDescription)")
            result.ok = false
            return result
        }
        var prepared: (prelude: LoomCompiler.PreparedPrelude, libraries: LoomLibraries)?
        let moduleParseCache = ModuleParseCache()
        var validator = InputValidator(prelude: preludeInputs)
        for name in names where isCompiled(name) {
            result.sources += 1
            let id = String(name.dropLast(".loom".count))
            let file = source.appendingPathComponent(name, isDirectory: false)
            let recordURL = cache.appendingPathComponent(id + ".inputs", isDirectory: false)
            let binaryURL = cache.appendingPathComponent(id + ".loomb", isDirectory: false)
            if let data = try? Data(contentsOf: recordURL), let record = try? JSONDecoder().decode(Record.self, from: data),
               record.inputs.first?.path == file.resolvedFile.path,
               validator.matches(record) {
                if record.module { continue }
                if let binary = try? Data(contentsOf: binaryURL) {
                    do {
                        try binary.write(to: output.appendingPathComponent(id + ".loomb", isDirectory: false))
                        result.screens += record.header.map { [$0] } ?? []
                        continue
                    } catch {}
                }
            }
            do {
                if prepared == nil { prepared = (try prelude(), libraries()) }
                guard let prepared else { continue }
                let compiled = try compile(file: file, prelude: prepared.prelude, libraries: prepared.libraries, moduleParseCache: moduleParseCache)
                result.compiled.append(name)
                result.screens += compiled.header.map { [$0] } ?? []
                if let binary = compiled.binary {
                    try binary.write(to: binaryURL)
                    try binary.write(to: output.appendingPathComponent(id + ".loomb", isDirectory: false))
                } else {
                    try? manager.removeItem(at: binaryURL)
                }
                let used = preludeInputs.isEmpty ? [] : [""] + compiled.preludeFamilies
                let recorded = cacheInputs(compiled.inputs) + used.compactMap { preludeInputs[preludeInputPrefix + $0] }
                try JSONEncoder().encode(Record(inputs: recorded, module: compiled.binary == nil, header: compiled.header)).write(to: recordURL)
            } catch {
                try? manager.removeItem(at: recordURL)
                log(String(describing: error))
                result.ok = false
            }
        }
        do {
            try LoomScreenHeader.manifest(result.screens).write(to: output.appendingPathComponent(LoomScreenHeader.manifestName, isDirectory: false))
        } catch {
            log("\(output.path): error: \(error.localizedDescription)")
            result.ok = false
        }
        return result
    }
}

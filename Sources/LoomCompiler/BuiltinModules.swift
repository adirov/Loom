import Foundation
import LoomCore

public enum LoomBuiltinModules {
    public static let names = ["loom:vec3", "loom:vec2", "loom:flight", "loom:wind", "loom:chase", "loom:steer", "loom:weather"]

    private static let lock = NSLock()
    private static var cache: [String: String] = [:]

    public static var hostNames: [String] { LoomHostModules.names }

    public static var hostSource: String { LoomHostModules.source }

    public static func isBuiltin(_ path: String) -> Bool {
        path.hasPrefix("loom:") || LoomHostModules.text(path) != nil
    }

    public static func text(_ path: String) -> String? {
        if let host = LoomHostModules.text(path) { return host }
        guard names.contains(path) else { return nil }
        lock.lock()
        defer { lock.unlock() }
        if let cached = cache[path] { return cached }
        let name = String(path.dropFirst(5))
        guard let url = LoomCompilerResources.bundle.url(forResource: name, withExtension: "loom", subdirectory: "Docs/modules"),
              let t = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        cache[path] = t
        return t
    }

    static func source(_ path: String) -> LoomModuleSource? {
        text(path).map { LoomModuleSource(id: path, text: $0) }
    }

    static let noFiles: LoomModuleResolver = { path, _ in
        throw CompileError(message: "module imports other than loom: modules require a resolver", line: 1, column: 1)
    }
}

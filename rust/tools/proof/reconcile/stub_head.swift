import Foundation

// Stubs for what the real override files lean on outside themselves. Everything else is cut from the real files.
// (SHA-256 below is the portable implementation; the real LoomSHA256 forwards to LoomWireSHA256.)

enum LoomRuntimeLimits { static let sourceBytes = 1 << 20 }

public enum LoomTrust { case user, app }

enum LoomFile {
    static func canOpen(fileName: String) -> Bool { (fileName as NSString).pathExtension.lowercased() == "loom" }
    static func source(_ bytes: Data, fileName: String) throws -> String {
        guard canOpen(fileName: fileName) else { throw LoomOverrideError("only .loom source files are accepted") }
        guard bytes.count <= LoomRuntimeLimits.sourceBytes, let source = String(data: bytes, encoding: .utf8) else { throw LoomOverrideError("expected UTF-8 Loom source of at most 1 MiB") }
        return source
    }
}

/// The compiler is stubbed: a source with BROKEN does not compile, the state is its `state NAME` lines,
/// and `meta sensitive` marks a sensitive screen.
public struct StateSlot { let name: String }
public struct Truthy { let isTruthy: Bool }
public struct Document { var state: [StateSlot]; var meta: [String: Truthy] }

func stubCompile(_ source: String) throws -> Document {
    if source.contains("BROKEN") { throw LoomOverrideError("broken") }
    let state = source.split(separator: "\n", omittingEmptySubsequences: false).compactMap { line -> StateSlot? in
        guard line.hasPrefix("state ") else { return nil }
        let rest = line.dropFirst("state ".count)
        return StateSlot(name: String(rest.split(omittingEmptySubsequences: false, whereSeparator: { $0 == " " || $0 == "=" }).first ?? ""))
    }
    return Document(state: state, meta: source.contains("meta sensitive") ? ["sensitive": Truthy(isTruthy: true)] : [:])
}

public final class LoomLibraries {
    func violation(_ document: Document, trust: LoomTrust) -> String? { nil }
    func refusingSensitive() -> LoomLibraries { self }
}

public struct LoomModuleSource { public let id: String; public let text: String }
public typealias LoomModuleResolver = (String, String?) throws -> LoomModuleSource

public enum LoomScreenOrigin: Equatable {
    case bundled
    case override(URL)
    case rejectedOverride(URL, String)
}

enum Clock { static var now = 1_700_000_000.0 }

extension URL {
    var standardizedFile: URL { standardizedFileURL }
    var resolvedFile: URL { standardizedFileURL.resolvingSymlinksInPath() }
}


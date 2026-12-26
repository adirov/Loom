import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public class LoomReadingDirectoryHost: LoomReadingHost {
    public let resolver: LoomScreenResolver
    public var vocabulary: LoomDocs.HostVocabulary
    let bundled: () -> [String: URL]
    let table: () -> [String: String]
    private let overrides: URL
    private let makeContext: () -> LoomUIContext

    init(resolver: LoomScreenResolver, bundled: @escaping () -> [String: URL], overrides: URL, vocabulary: LoomDocs.HostVocabulary, context: @escaping () -> LoomUIContext, strings: @escaping () -> [String: String]) {
        self.overrides = overrides
        self.bundled = bundled
        var resolver = resolver
        resolver.libraries = context().libraries
        resolver.baselineSource = { bundled()[$0] }
        self.resolver = resolver
        self.vocabulary = vocabulary
        self.makeContext = context
        self.table = strings
    }

    convenience init(overrides: URL, root: URL?, profile: LoomHostProfile, libraries: [LoomLibrary]) {
        lazy var bundledScreens = root.map { LoomPortableCheck.repositoryScreens(root: $0) } ?? [:]
        let themeDirectory = Self.themeDirectory(overrides: overrides, root: root, tooling: profile.tooling)
        let theme = themeDirectory.flatMap { LoomThemeArtifact.themes(in: $0).first?.theme } ?? .light
        let strings = root.flatMap { root in profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } } ?? [:]
        var context = LoomUIContext(theme: theme, localize: { strings[$0] ?? $0 })
        context.libraries = LoomPortableCheck.buildRegistry(profile: profile, libraries: libraries)
        self.init(resolver: LoomScreenResolver(directory: overrides, prelude: profile.prelude), bundled: { bundledScreens }, overrides: overrides,
                  vocabulary: Self.vocabulary(theme, themeDirectory: themeDirectory), context: { context }, strings: { strings })
    }

    public static func themeDirectory(overrides: URL, root: URL?, tooling: LoomHostTooling) -> URL? {
        let directories = [overrides.appendingPathComponent("theme")] + (root.flatMap { root in tooling.themeDirectory.map { [root.appendingPathComponent($0)] } } ?? [])
        return directories.first { FileManager.default.fileExists(atPath: $0.appendingPathComponent("themes.json").path) }
    }

    public static func vocabulary(_ theme: LoomTheme, themeDirectory: URL?) -> LoomDocs.HostVocabulary {
        .init(colors: theme.colors.keys.sorted(), fonts: theme.fontSizes.keys.sorted(), images: themeDirectory.map { LoomThemeArtifact.exportedImageNames(in: $0) } ?? [])
    }

    public var context: LoomUIContext { makeContext() }
    public var overrideLibraries: LoomLibraries { resolver.overrideLibraries }
    public var overrideTrust: LoomTrust { resolver.documentTrust }

    public func changeRefusal(id: String) -> String? {
        if let problem = resolver.moduleLock(id) { return problem }
        return resolver.changeRefusal(id: id, bundled: bundledDocument(of: id))
    }

    public func moduleImporters(of id: String) -> [String]? {
        guard let catalog = LoomScreenResolver.sources, catalog.isModule(id) else { return nil }
        return catalog.importers(of: id)
    }

    public func checkModule(id: String, source: String) -> [String: Any] {
        var out: [String: Any] = [:]
        let compiled = resolver.compileImporters(module: id, source: source)
        guard !compiled.isEmpty else {
            return ["errors": [["line": 0, "column": 0, "message": "no screen imports \(id), so the change can't be checked"]]]
        }
        var checked: [String] = []
        for entry in compiled {
            switch entry.result {
            case let .success(document):
                if let problem = resolver.overrideLibraries.violation(document, trust: resolver.documentTrust) {
                    return ["errors": [["line": 0, "column": 0, "message": "\(entry.screen): \(problem)"]]]
                }
                if let bundled = bundledDocument(of: entry.screen), let problem = LoomScreenResolver.contractViolation(document, against: bundled) {
                    out["contract"] = "\(entry.screen): \(problem)"
                }
                checked.append(entry.screen)
            case let .failure(error as LoomCompilation.Failure):
                return ["errors": [LoomReadingTools.errorEntry(error, message: "\(entry.screen) does not compile with this change: \(error.message)", source: source)]]
            case let .failure(error):
                return ["errors": [["line": 0, "column": 0, "message": "\(entry.screen) does not compile with this change: \(error)"]]]
            }
        }
        out["checked"] = checked
        return out
    }

    public func draft(of id: String) -> String? { nil }

    public var prelude: String? { resolver.prelude }

    private func overrideFiles() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: overrides.path)) ?? [])
            .filter { $0.hasSuffix(".loom") && !$0.hasSuffix(".default.loom") && $0 != "components.loom" }
            .map { ($0 as NSString).deletingPathExtension }
            .filter { LoomReadingTools.isValidScreenId($0) }
    }

    public func screens() -> [(id: String, origin: String)] {
        let overridden = Set(overrideFiles())
        let ids = Set(bundled().keys).union(overridden)
        let tracked = resolver.tracksVersions
        return ids.sorted().map { id in
            guard overridden.contains(id) else { return (id, bundledOrigin(id)) }
            guard tracked else { return (id, "override") }
            return (id, resolver.activeOverrideSource(id: id) == nil ? "bundled, change waiting to be redone" : "override")
        }
    }

    func bundledOrigin(_ id: String) -> String { "bundled" }

    public func source(of id: String) -> String? {
        guard LoomReadingTools.isValidScreenId(id) else { return nil }
        if resolver.tracksVersions {
            return resolver.activeOverrideSource(id: id) ?? bundledSource(of: id)
        }
        let url = overrides.appendingPathComponent("\(id).loom")
        if let text = try? String(contentsOf: url, encoding: .utf8) { return text }
        return bundledSource(of: id)
    }

    public func bundledSource(of id: String) -> String? {
        guard let url = bundled()[id], url.pathExtension == "loom" else { return nil }
        return try? resolver.baselineText(for: id, bundledURL: url)
    }

    public func bundledDocument(of id: String) -> Document? {
        guard let url = bundled()[id] else { return nil }
        if let active = LoomScreenResolver.versioning?.baselineDocument { return active(id) }
        if let doc = try? Document(data: Data(contentsOf: url.deletingPathExtension().appendingPathExtension("loomb")), limits: .bundled) { return doc }
        let file = url.standardizedFileURL.resolvingSymlinksInPath()
        return (try? String(contentsOf: file, encoding: .utf8)).flatMap { try? LoomCompilation.document($0, prelude: prelude, libraries: libraries, trust: .app, modules: LoomModules.fileResolver(root: file.deletingLastPathComponent()), sourceID: file.path) }
    }

    public func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?) {
        let screenID = id.flatMap { LoomReadingTools.isValidScreenId($0) ? $0 : nil }
        if useCurrentSource, let screenID, resolver.overrideURL(id: screenID)?.pathExtension != "loom", let url = bundled()[screenID] {
            let file = url.standardizedFileURL.resolvingSymlinksInPath()
            return (resolver.baselineModules(for: screenID, bundledURL: file), file.path)
        }
        let sourceID = screenID.map { overrides.standardizedFileURL.resolvingSymlinksInPath().appendingPathComponent($0 + ".loom").path }
        return (resolver.overrideModuleResolver(for: screenID), sourceID)
    }

    public func components() -> String {
        resolver.componentsURL.flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""
    }

    public func strings(matching query: String, limit: Int) -> [(key: String, value: String)] {
        LoomPortableFind.matchingStrings(query, in: table(), limit: limit)
    }
}

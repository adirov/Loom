import Foundation
import LoomCore

public enum LoomCompiler {
    static let preludeBase = 1 << 40

    public static func compile(_ source: String, prelude: String? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, preparePrelude: { try prelude.map(PreparedPrelude.init) }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false).document
    }

    public struct PreparedPrelude {
        #if LOOM_NO_SWIFT_ENGINE
        let text: String
        public let familyNames: [String]
        #else
        fileprivate var core: PreludeParts
        fileprivate let families: PreludeFamilyIndex?
        fileprivate var appended: PreludeParts?
        fileprivate var appendedFamilies = Set<Int>()

        public init(_ source: String) throws {
            if let bundle = LoomPreludeBundle(source) {
                try self.init(bundle)
            } else {
                self.init(core: try PreludeParts.parse(source, ordinal: 0), families: nil)
            }
        }

        private init(core: PreludeParts, families: PreludeFamilyIndex?) {
            self.core = core
            self.families = families
        }

        init(_ bundle: LoomPreludeBundle) throws {
            let cache = PreludeSectionCache.shared
            let coreSection = cache.section(name: "", ordinal: 0, text: bundle.core)
            self.init(core: try coreSection.parts(), families: PreludeFamilyIndex(core: coreSection, families: bundle.families.enumerated().map {
                cache.section(name: $0.element.name, ordinal: $0.offset + 1, text: $0.element.text)
            }))
        }

        public func appending(_ source: String) throws -> PreparedPrelude {
            let parts = try PreludeParts.parse(source, ordinal: 0)
            if let duplicate = parts.types.keys.first(where: declaresType) {
                throw CompileError(message: "duplicate type \(duplicate)", line: 1, column: 1)
            }
            var result = self
            guard let families else {
                result.core.add(parts)
                return result
            }
            if var overlay = result.appended {
                overlay.add(parts)
                overlay.joinReferences()
                result.appended = overlay
            } else {
                result.appended = parts
            }
            families.collect(source, into: &result.appendedFamilies)
            return result
        }

        private func declaresType(_ name: String) -> Bool {
            if core.types[name] != nil || appended?.types[name] != nil { return true }
            guard let families, let index = families.owner[name] else { return false }
            return (try? families.families[index].parts().types[name]) != nil
        }

        public var familyNames: [String] { families?.names ?? [] }

        public func families(referencing texts: [String]) -> [(name: String, text: String)] {
            guard let families else { return [] }
            return self.families(naming: texts.map(LoomWordScan.init)).map { (families.families[$0].name, families.families[$0].text) }
        }

        func families(naming texts: [LoomWordScan]) -> [Int] {
            families?.needed(naming: texts, including: appendedFamilies) ?? []
        }

        func resolved(_ used: [Int]) throws -> PreludeParts {
            guard let families else { return core }
            var parts = try families.combined(used)
            if let appended { parts.add(appended) }
            return parts
        }
        #endif
    }

    static func identicalSource(_ cached: String, _ source: String) -> Bool {
        #if canImport(ObjectiveC)
        return (cached as NSString).isEqual(to: source)
        #else
        return cached.utf8.elementsEqual(source.utf8)
        #endif
    }

    #if !LOOM_NO_SWIFT_ENGINE
    static func identicalLiteral(_ a: Value, _ b: Value) -> Bool {
        switch (a, b) {
        case let (.string(x), .string(y)):
            return identicalSource(x, y)
        case let (.list(x), .list(y)):
            return x.elementsEqual(y, by: identicalLiteral)
        case let (.record(x), .record(y)):
            return x.keys == y.keys && x.values.elementsEqual(y.values, by: identicalLiteral)
        default:
            return a == b
        }
    }

    #endif

    public final class PreludeCache {
        private let lock = NSLock()
        private let capacity: Int
        private var entries: [(source: String, prelude: PreparedPrelude)] = []

        public init(capacity: Int = 1) {
            self.capacity = max(1, capacity)
        }

        fileprivate func prepare(_ source: String) throws -> PreparedPrelude {
            lock.lock()
            defer { lock.unlock() }
            if let index = entries.firstIndex(where: { identicalSource($0.source, source) }) {
                let entry = entries.remove(at: index)
                entries.insert(entry, at: 0)
                return entry.prelude
            }
            let prelude = try PreparedPrelude(source)
            entries.insert((source, prelude), at: 0)
            if entries.count > capacity { entries.removeLast(entries.count - capacity) }
            return prelude
        }
    }

    public static func compile(_ source: String, prelude: PreparedPrelude, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: trust, resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false).document
    }

    static func compile(_ source: String, prelude: PreparedPrelude, libraries: LoomLibraries, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, moduleParseCache: ModuleParseCache? = nil, usedFamilies: ([String]) -> Void, spent: (Int) -> Void = { _ in }) throws -> Document {
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: trust, resources: resources, modules: modules, sourceID: sourceID, warnings: nil, includesSourceMap: false, moduleParseCache: moduleParseCache, usedFamilies: usedFamilies, spent: spent).document
    }

    package static func compile(_ source: String, prelude: PreparedPrelude, libraries: LoomLibraries, trust: LoomTrust, resources: ((String) -> String?)?, modules: LoomModuleResolver?, sourceID: String? = nil, theme: LoomThemeVocabulary?, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)?, localizationReferences: (([(key: String, line: Int)]) -> Void)?) throws -> Document {
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings,
                            includesSourceMap: false, localizationReferences: localizationReferences).document
    }

    public static func compileWithSourceMap(_ source: String, prelude: String? = nil, preludeCache: PreludeCache? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        try compileDocument(source, preparePrelude: { try prelude.map { try preludeCache?.prepare($0) ?? PreparedPrelude($0) } }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: true)
    }

    package static func compileWithSourceMap(_ source: String, prelude: String?, preludeCache: PreludeCache, libraries: LoomLibraries?, trust: LoomTrust, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver?, sourceID: String?, moduleParseCache: ModuleParseCache?, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)?) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        try compileDocument(source, preparePrelude: { try prelude.map(preludeCache.prepare) }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: true,
                            moduleParseCache: moduleParseCache)
    }

    package static func compileForBuild(_ source: String, prelude: PreparedPrelude?, libraries: LoomLibraries?, resources: ((String) -> String?)?, modules: LoomModuleResolver?, sourceID: String, moduleParseCache: ModuleParseCache? = nil, theme: LoomThemeVocabulary? = nil, usedFamilies: ([String]) -> Void = { _ in }, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        #if LOOM_NO_SWIFT_ENGINE
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: .app, resources: resources, modules: modules, sourceID: sourceID, theme: theme, warnings: warnings, includesSourceMap: false, moduleParseCache: moduleParseCache, usedFamilies: usedFamilies, prune: true).document
        #else
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: .app, resources: resources, modules: modules, sourceID: sourceID, theme: theme, warnings: warnings, includesSourceMap: false, moduleParseCache: moduleParseCache, usedFamilies: usedFamilies).document.withoutUnusedExpressions()
        #endif
    }
}

struct TypeCompletion: Error {
    static let marker = "@loomCompleteMember"
    let fields: [(String, String)]
    let isEnum: Bool
}

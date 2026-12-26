import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

public struct LoomCheckIssue: Equatable {
    public let file: String
    public let line: Int?
    public let column: Int?
    public let severity: String
    public let message: String
    public let fix: LoomSourceFix?

    public init(file: String, line: Int? = nil, column: Int? = nil, severity: String, message: String, fix: LoomSourceFix? = nil) {
        self.file = file
        self.line = line
        self.column = column
        self.severity = severity
        self.message = message
        self.fix = fix
    }

    public var isError: Bool { severity == "error" }

    public var formattedLine: String {
        let location = line.map { ":\($0)" + (column.map { $0 > 0 ? ":\($0)" : "" } ?? "") } ?? ""
        return "\(file)\(location) \(message)"
    }

    public var dictionary: [String: Any] {
        var dict: [String: Any] = ["file": file, "severity": severity, "message": message]
        if let line { dict["line"] = line }
        if let column { dict["column"] = column }
        if fix != nil { dict["repairable"] = true }
        return dict
    }
}

public struct LoomCheckReport {
    public internal(set) var files = 0
    public internal(set) var checked = 0
    public internal(set) var nodes = 0
    public internal(set) var issues: [LoomCheckIssue] = []
    public internal(set) var message = ""
    public internal(set) var costs: [String: LoomScreenCost] = [:]
    public internal(set) var costLimits: [String: [String: Double]] = [:]
    public internal(set) var costLimitSources: [String: String] = [:]
    public internal(set) var costRegressions: [String: [String]] = [:]
    public internal(set) var repaired: [LoomCheckIssue] = []
    var changes: [LoomCheckFix.Change] = []

    public var errors: Int { issues.filter(\.isError).count }
    public var skipped: Int { issues.filter { $0.severity == "skipped" }.count }
    public var warnings: Int { issues.count - errors - skipped }
    public var diff: String { changes.map(\.diff).joined(separator: "\n") }

    mutating func add(_ other: LoomCheckReport) {
        files += other.files
        checked += other.checked
        nodes += other.nodes
        issues += other.issues
        costs.merge(other.costs) { _, new in new }
        costLimits.merge(other.costLimits) { _, new in new }
        costLimitSources.merge(other.costLimitSources) { _, new in new }
        costRegressions.merge(other.costRegressions) { _, new in new }
        repaired += other.repaired
        changes += other.changes
    }

    public var ok: Bool { errors == 0 }

    public var payload: [String: Any] {
        var result: [String: Any] = ["files": files, "checked": checked, "nodes": nodes, "issues": issues.map(\.dictionary)]
        if !repaired.isEmpty { result.merge(["repaired": repaired.map(\.dictionary), "diff": diff]) { _, new in new } }
        if costs.count == 1, let file = costs.keys.first {
            result["cost"] = costs[file]?.dictionary(withTop: true)
            result["costLimit"] = costLimits[file]
            result["costLimitSource"] = costLimitSources[file]
            result["costRegressions"] = costRegressions[file]
        } else if costs.count > 1 {
            result["cost"] = Dictionary(uniqueKeysWithValues: costs.map { file, cost in
                (file, cost.dictionary(withTop: costRegressions[file] != nil))
            })
            if !costLimits.isEmpty { result["costLimit"] = costLimits }
            if !costLimitSources.isEmpty { result["costLimitSource"] = costLimitSources }
            if !costRegressions.isEmpty { result["costRegressions"] = costRegressions }
        }
        return result
    }

    public var json: Data {
        (try? JSONSerialization.data(withJSONObject: payload.merging(["ok": ok]) { _, ok in ok }, options: [.sortedKeys])) ?? Data()
    }
}

public enum LoomPortableCheck {
    public static func repositoryScreens(root: URL) -> [String: URL] {
        var out: [String: URL] = [:]
        let packages = root.appendingPathComponent("packages")
        for package in (try? FileManager.default.contentsOfDirectory(at: packages, includingPropertiesForKeys: nil)) ?? [] {
            let sources = package.appendingPathComponent("Sources")
            for target in (try? FileManager.default.contentsOfDirectory(at: sources, includingPropertiesForKeys: nil)) ?? [] {
                let dir = target.appendingPathComponent("Loom")
                for file in (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
                    where file.pathExtension == "loom" && !file.lastPathComponent.hasSuffix(".test.loom") && !file.lastPathComponent.hasSuffix(".mock.loom") {
                    if !FileManager.default.fileExists(atPath: file.deletingPathExtension().appendingPathExtension("loomb").path),
                       let source = try? String(contentsOf: file, encoding: .utf8), LoomCompiler.isModuleSource(source) { continue }
                    out[file.deletingPathExtension().lastPathComponent] = file
                }
            }
        }
        return out
    }

    static func followingLink(_ folder: URL) -> URL {
        (try? FileManager.default.destinationOfSymbolicLink(atPath: folder.path)) == nil ? folder : folder.resolvedFile
    }

    public static func walk(_ folder: URL, matching: (URL) -> Bool) -> [URL] {
        let skipped = ["submodules", "third-party", "node_modules"]
        var urls: [URL] = []
        #if os(Windows)
        var folders = [folder]
        while let next = folders.popLast() {
            for name in (try? FileManager.default.contentsOfDirectory(atPath: next.path)) ?? [] where !name.hasPrefix(".") {
                let url = next.appendingPathComponent(name, isDirectory: false)
                let values = try? url.resourceValues(forKeys: [.isDirectoryKey, .isHiddenKey])
                if values?.isHidden == true { continue }
                if matching(url) { urls.append(url) }
                if values?.isDirectory == true, !skipped.contains(name), (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) == nil { folders.append(url) }
            }
        }
        #else
        let walker = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: [], options: [.skipsHiddenFiles, .skipsPackageDescendants])
        while let url = walker?.nextObject() as? URL {
            if skipped.contains(url.lastPathComponent) { walker?.skipDescendants() }
            if matching(url) { urls.append(url) }
        }
        #endif
        return urls.sorted { $0.path < $1.path }
    }

    public static func resolveScreen(_ value: String, root: URL?, currentDirectory: URL) throws -> URL {
        let path = URL(fileURLWithPath: value, relativeTo: currentDirectory).standardizedFile
        if FileManager.default.fileExists(atPath: path.path) { return path }
        if let root, let file = repositoryScreens(root: root)[value] { return file }
        throw LoomToolError("screen or path not found: \(value)")
    }

    public static func checkFiles(_ path: URL?, root: URL?, currentDirectory: URL) throws -> [URL] {
        func withSidecars(_ screen: URL) -> [URL] {
            let stem = screen.deletingPathExtension()
            let companions = ["test.loom", "mock.loom", "mock.json"].map(stem.appendingPathExtension)
            return [screen] + companions.filter { FileManager.default.fileExists(atPath: $0.path) }
        }
        var directory: ObjCBool = false
        if let path, FileManager.default.fileExists(atPath: path.path, isDirectory: &directory), !directory.boolValue {
            return path.pathExtension == "loom" && !path.deletingPathExtension().lastPathComponent.hasSuffix(".test") &&
                !path.deletingPathExtension().lastPathComponent.hasSuffix(".mock") ? withSidecars(path) : [path]
        }
        if path == nil, let root {
            let screens = repositoryScreens(root: root)
            guard !screens.isEmpty else { throw LoomToolError("no Loom screens in \(root.path)") }
            return screens.values.flatMap(withSidecars).sorted { $0.path < $1.path }
        }
        let folder = path ?? currentDirectory
        let files = walk(followingLink(folder)) { $0.pathExtension == "loom" || $0.lastPathComponent.hasSuffix(".mock.json") }
        guard !files.isEmpty else { throw LoomToolError("no Loom sources in \(folder.path)") }
        return files
    }

    public static func fixtureRegistry(for screen: URL, base: LoomLibraries) throws -> LoomLibraries {
        let manifest = screen.deletingPathExtension().appendingPathExtension("libraries.json")
        guard FileManager.default.fileExists(atPath: manifest.path) else { return base }
        let library = try LoomLibraryManifest.load(manifest)
        guard base.libraries[library.name] == nil else { return base }
        let local = LoomLibraries().merged(with: base)
        local.declare(library)
        return local
    }

    public static func loadStrings(_ url: URL) -> [String: String] {
        (NSDictionary(contentsOf: url) as? [String: String]) ?? [:]
    }

    public static func buildRegistry(profile: LoomHostProfile, libraries: [LoomLibrary]) -> LoomLibraries {
        let built = profile.libraries()
        for library in libraries where built.libraries[library.name] == nil {
            built.declare(library)
        }
        return built
    }

    public static func compileScreen(
        _ file: URL,
        source: String? = nil,
        prelude: LoomCompiler.PreparedPrelude,
        registry: LoomLibraries,
        trust: LoomTrust = .app,
        theme: LoomThemeVocabulary? = nil,
        performanceChecks: Bool = true,
        localizationReferences: (([(key: String, line: Int)]) -> Void)? = nil,
        warnings: ((CompileError) -> Void)? = nil
    ) throws -> Document {
        let text = try source ?? String(contentsOf: file, encoding: .utf8)
        let folder = file.deletingLastPathComponent()
        let resolvedFolder = folder.resolvedFile
        let document = try LoomCompiler.compile(
            text,
            prelude: prelude,
            libraries: registry,
            trust: trust,
            resources: LoomSVG.fileResolver(base: folder),
            modules: LoomModules.fileResolver(root: LoomScreenBuild.moduleRoot(from: resolvedFolder)),
            sourceID: resolvedFolder.appendingPathComponent(file.lastPathComponent).path,
            theme: theme,
            performanceChecks: performanceChecks,
            warnings: warnings,
            localizationReferences: localizationReferences
        )
        document.symbols?.assignRootFile(file.lastPathComponent, directories: [folder.path, resolvedFolder.path])
        return document
    }

    static func screenGroups(_ files: [URL]) -> [ArraySlice<URL>] {
        var groups: [ArraySlice<URL>] = []
        var start = files.startIndex
        for index in files.indices.dropFirst() where !isSidecar(files[index]) {
            groups.append(files[start..<index])
            start = index
        }
        if start < files.endIndex { groups.append(files[start...]) }
        return groups
    }

    private static func isSidecar(_ file: URL) -> Bool {
        [".test.loom", ".mock.loom", ".mock.json"].contains { file.lastPathComponent.hasSuffix($0) }
    }

    private static func examine(
        _ group: ArraySlice<URL>,
        source: String? = nil,
        among files: [URL],
        strings: [String: String],
        registry baseRegistry: LoomLibraries,
        prelude: LoomSharedPrelude,
        trust: LoomTrust,
        theme: LoomThemeVocabulary?
    ) -> LoomCheckReport {
        func compileScreen(
            _ file: URL,
            registry: LoomLibraries,
            localizationReferences: (([(key: String, line: Int)]) -> Void)? = nil,
            warnings: ((CompileError) -> Void)? = nil
        ) throws -> Document {
            try Self.compileScreen(
                file,
                source: file == group.first ? source : nil,
                prelude: try prelude.get(),
                registry: registry,
                trust: trust,
                theme: theme,
                localizationReferences: localizationReferences,
                warnings: warnings
            )
        }

        var found = LoomCheckReport()
        found.files = group.count
        var previousScreen: (url: URL, document: Document)?
        for file in group {
            do {
                if file.lastPathComponent.hasSuffix(".test.loom") {
                    let source = try String(contentsOf: file, encoding: .utf8)
                    let tests = try LoomFixtureBlock.parse(source, keyword: "test")
                    guard !tests.isEmpty else { throw LoomToolError("expected at least one test") }
                    let testIssues = checkTestCommands(tests, file: file)
                    if !testIssues.isEmpty {
                        found.issues += testIssues
                        continue
                    }
                } else if file.lastPathComponent.hasSuffix(".mock.loom") || file.lastPathComponent.hasSuffix(".mock.json") {
                    let screen = file.deletingPathExtension().deletingPathExtension().appendingPathExtension("loom")
                    let registry = try fixtureRegistry(for: screen, base: baseRegistry)
                    let doc: Document
                    do {
                        if let previousScreen, previousScreen.url == screen.standardizedFile {
                            doc = previousScreen.document
                        } else {
                            doc = try compileScreen(screen, registry: registry)
                        }
                    } catch let error as CompileError {
                        let path = screen.standardizedFile.path
                        if files.contains(where: { $0.standardizedFile.path == path }) {
                            found.issues.append(LoomCheckIssue(file: file.path, severity: "skipped", message: "skipped: \(screen.lastPathComponent) does not compile"))
                        } else {
                            found.issues.append(LoomCheckIssue(file: error.file ?? screen.path, line: error.line, column: error.column, severity: "error", message: error.message))
                        }
                        continue
                    }
                    let scenarios = try LoomScenarioFile.load(beside: screen)
                    for name in scenarios.names {
                        do {
                            try scenarios.resolve(name).validate(document: doc, registry: registry)
                        } catch {
                            throw LoomToolError("\(name): \(error)")
                        }
                    }
                } else {
                    previousScreen = nil
                    func checkLocalization(_ references: [(key: String, line: Int)]) {
                        for reference in references where strings[reference.key] == nil {
                            found.issues.append(LoomCheckIssue(file: file.path, line: reference.line, severity: "error", message: "unknown localization key \(reference.key)"))
                        }
                    }
                    do {
                        let registry = try fixtureRegistry(for: file, base: baseRegistry)
                        let doc = try compileScreen(file, registry: registry, localizationReferences: strings.isEmpty ? nil : checkLocalization) { warning in
                            found.issues.append(LoomCheckIssue(file: warning.file ?? file.path, line: warning.line, column: warning.column, severity: warning.strict ? "error" : "warning", message: warning.message, fix: warning.file == nil ? warning.fix : nil))
                        }
                        previousScreen = (file.standardizedFile, doc)
                        found.nodes += doc.nodes.count
                        let cost = LoomScreenCost.estimate(doc)
                        let budget = try LoomScreenBudget(doc, file: file)
                        found.costs[file.path] = cost
                        if !budget.costLimits.isEmpty {
                            found.costLimits[file.path] = budget.costLimits
                            found.costLimitSources[file.path] = budget.costSource
                            let regressions = cost.regressions(over: budget.costLimits)
                            if !regressions.isEmpty {
                                found.costRegressions[file.path] = regressions
                                found.issues += regressions.map { LoomCheckIssue(file: file.path, severity: "warning", message: "screen cost budget: \($0)") }
                            }
                        }
                    } catch let error as CompileError where error.isViewlessModule {}
                }
                found.checked += 1
            } catch let error as CompileError {
                found.issues.append(LoomCheckIssue(file: error.file ?? file.path, line: error.line, column: error.column, severity: "error", message: error.message))
            } catch {
                found.issues.append(LoomCheckIssue(file: file.path, severity: "error", message: String(describing: error)))
            }
        }
        return found
    }

    private static func repaired(_ found: LoomCheckReport, _ file: URL, examine: (String) -> LoomCheckReport) -> LoomCheckReport {
        guard found.issues.contains(where: { $0.fix != nil }), let source = try? String(contentsOf: file, encoding: .utf8) else { return found }
        let (text, left, repaired) = LoomCheckFix.run(source, found, issues: \.issues, check: examine)
        guard let change = LoomCheckFix.Change(file, from: source, to: text) else { return found }
        var result = left
        result.repaired = repaired
        result.changes = [change]
        return result
    }

    public static func check(
        path: URL?,
        root: URL?,
        currentDirectory: URL,
        profile: LoomHostProfile = .current,
        libraries: [LoomLibrary] = [],
        registry providedRegistry: LoomLibraries? = nil,
        trust: LoomTrust = .app,
        strings providedStrings: [String: String]? = nil,
        theme: LoomThemeVocabulary? = nil,
        fix: Bool = false,
        dryRun: Bool = false
    ) throws -> LoomCheckReport {
        let files = try checkFiles(path, root: root, currentDirectory: currentDirectory)
        let baseRegistry = providedRegistry ?? buildRegistry(profile: profile, libraries: libraries)
        let strings = providedStrings ?? (root.flatMap { root in
            profile.tooling.stringsPath.map { loadStrings(root.appendingPathComponent($0)) }
        } ?? [:])
        let prelude = LoomSharedPrelude(profile.prelude ?? "")
        let parts = LoomScreenWorkers.map(screenGroups(files)) { group in
            func examined(_ source: String? = nil) -> LoomCheckReport {
                examine(group, source: source, among: files, strings: strings, registry: baseRegistry, prelude: prelude, trust: trust, theme: theme)
            }
            return fix ? repaired(examined(), group[group.startIndex], examine: examined) : examined()
        }
        var found = LoomCheckReport()
        for part in parts { found.add(part) }
        var known: Set<String> = []
        found.issues = found.issues.filter { known.insert($0.formattedLine).inserted }
        let folder = path.map { files.first == $0 ? $0.deletingLastPathComponent() : $0 } ?? root ?? currentDirectory
        for change in dryRun ? [] : found.changes {
            do { try change.write(inside: folder) } catch {
                found.issues.append(LoomCheckIssue(file: change.file.path, severity: "error", message: "--fix wrote nothing to this file: \(error)"))
                found.repaired.removeAll { $0.file == change.file.path }
            }
        }
        var sources: [String: String] = [:]
        func excerpt(_ issue: LoomCheckIssue) -> String? {
            guard let line = issue.line, let column = issue.column, column > 0 else { return nil }
            if sources[issue.file] == nil { sources[issue.file] = (try? String(contentsOfFile: issue.file, encoding: .utf8)) ?? "" }
            return sources[issue.file].flatMap { CompileError.excerpt($0, line: line, column: column) }
        }
        let ranked = found.issues.filter(\.isError) + found.issues.filter { !$0.isError }
        let lines = ranked.prefix(12).map { issue in
            let line = issue.formattedLine + (issue.fix == nil ? "" : " [--fix repairs this]")
            return excerpt(issue).map { line + "\n" + $0.split(separator: "\n").map { "    " + $0 }.joined(separator: "\n") } ?? line
        }
        let errors = found.errors, warnings = found.warnings, skipped = found.skipped
        let sidecars = files.filter(isSidecar).count
        let counts = sidecars > 0 ? " (\(files.count - sidecars) screens, \(sidecars) sidecars)" : ""
        let summary = "Checked \(found.checked)/\(files.count) files\(counts), \(errors) errors, \(warnings) warnings" + (skipped > 0 ? ", \(skipped) skipped" : "")
        let repairable = found.issues.filter { $0.fix != nil }.count
        let advice = repairable > 0 ? ["--fix can repair \(repairable), \(errors + warnings - repairable) need a person"] : []
        let places = found.repaired.prefix(12).map { "  \($0.file):\($0.line ?? 0):\($0.column ?? 0)" }
        let outcome = fix ? ["\(dryRun ? "--fix would repair" : "Repaired") \(found.repaired.count) findings in \(Set(found.repaired.map(\.file)).count) files"] + places : []
        let costLines = found.costs.keys.sorted().flatMap { file -> [String] in
            guard let cost = found.costs[file], found.costs.count == 1 || found.costRegressions[file] != nil else { return [] }
            return [cost.text(file: file)] + cost.top.map(\.text)
        }
        found.message = (outcome + (dryRun && !found.diff.isEmpty ? [found.diff] : []) + [summary] + advice + lines + costLines).joined(separator: "\n")
        return found
    }

    package static func checkTestCommands(_ tests: [LoomFixtureBlock], file: URL) -> [LoomCheckIssue] {
        var issues: [LoomCheckIssue] = []
        for test in tests {
            for (index, step) in test.steps.enumerated() {
                let message: String
                if LoomScenario.testSetupCommands.contains(step.name) {
                    guard index != 0 else { continue }
                    message = "\(step.name) must be the first step of a test"
                } else {
                    guard !LoomScenario.actionCommands.contains(step.name) else { continue }
                    message = LoomScenario.unknownTestCommand(step.name)
                }
                issues.append(LoomCheckIssue(file: file.path, line: step.line, severity: "error", message: message))
            }
        }
        return issues
    }
}

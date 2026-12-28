#if DEBUG
import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public final class LoomLiveRegistry {
    public static var shared: LoomLiveRegistry?

    public typealias CheckoutCompiler = ([UInt8]) -> [UInt8]?
    private let checkoutCompiler: CheckoutCompiler?
    private var compilerLibraries: (revision: Int, data: [UInt8])?

    private func compileCheckout(_ compile: CheckoutCompiler, source: String, id: String, prelude: String, libraries: LoomLibraries, revision: Int, modules: LoomModuleResolver) throws -> Document {
        var request = [UInt8]()
        func append<Bytes: Collection>(_ bytes: Bytes) where Bytes.Element == UInt8 {
            let size = UInt32(bytes.count)
            for shift in [0, 8, 16, 24] { request.append(UInt8(truncatingIfNeeded: size >> shift)) }
            request.append(contentsOf: bytes)
        }
        if let known = compilerLibraries, known.revision == revision {
            request = known.data
        } else {
            for library in libraries.libraries.values { append(try LoomLibraryManifest.data(library)) }
            append(Data())
            compilerLibraries = (revision, request)
        }
        append(source.utf8)
        append(id.utf8)
        append(prelude.utf8)
        for _ in 0 ... 256 {
            guard let answer = compile(request), let status = answer.first else { break }
            if status == 1 { return try Document(data: Data(answer.dropFirst()), limits: .bundled) }
            if status == 0 { throw LoomOverrideError(String(decoding: answer.dropFirst(), as: UTF8.self)) }
            let pair = answer.dropFirst().split(separator: 0, omittingEmptySubsequences: false)
            guard status == 2, pair.count == 2 else { break }
            let path = String(decoding: pair[0], as: UTF8.self), importer = String(decoding: pair[1], as: UTF8.self)
            let module = try LoomBuiltinModules.text(path).map { LoomModuleSource(id: path, text: $0) } ?? modules(path, importer.isEmpty ? nil : importer)
            append(path.utf8)
            append(importer.utf8)
            append(module.id.utf8)
            append(module.text.utf8)
        }
        throw LoomOverrideError("Invalid checkout compiler response")
    }

    public let revisions = LoomLiveRevisions()
    public let root: URL
    private let bundledPrelude: String
    private let readPrelude: () -> String?
    private var currentPrelude: String
    private let readStrings: () -> [String: [String: String]]?
    private var strings: [String: [String: String]] = [:]
    private var appearance = Appearance()
    private let appearanceId = ".appearance"
    private let preludeId = ".prelude"
    private let librariesId = ".libraries"
    private let mocksId = ".mocks"
    private let sourcePrefix = ".source:"

    private struct Appearance: Decodable, Equatable {
        var colors: [String: String]?
        var fonts: [String: Font]?

        struct Font: Decodable, Equatable {
            let size: CGFloat
            let weight: String
        }
    }

    private let tooling: LoomHostTooling
    private var themeURL: URL? { tooling.themeOverridePath.map { root.appendingPathComponent($0) } }
    private let rules: LoomLiveRules

    public var prelude: String { locked { currentPrelude } }
    private let bundledLibraries: LoomLibraries
    private var currentLibraries: LoomLibraries
    private var librariesRevision = 0
    private var librariesAreBundled = true
    private var serviceRefused = false
    private let readLibraries: () -> LoomLibraries?

    public var libraries: LoomLibraries { locked { currentLibraries } }

    public var declarationsChanged: Bool { locked { !librariesAreBundled } }
    private let queue = DispatchQueue(label: "loom.checkout", qos: .userInitiated)
    private let lock = NSLock()
    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
    private var registered: [String: URL] = [:]
    private var paths: [String: URL] = [:]
    private var previousInputs: [String: Input] = [:]
    private var baselines: [String: Baseline] = [:]
    private var notifiedSources: [String: Data] = [:]
    private var events: LoomSourceEvents?
    private var polledFiles: [String: FileStamp] = [:]
    private let debounce: TimeInterval
    private let longestDelay: TimeInterval
    private var pendingPaths: Set<String> = []
    private var pendingRescan = false
    private var pendingSince: DispatchTime?
    private var pendingFlush: DispatchWorkItem?
    private var compileCounts: [String: Int] = [:]

    private struct FileStamp: Equatable {
        let number: Int?
        let size: Int?
        let date: Date?

        init?(_ path: String) {
            guard let facts = try? FileManager.default.attributesOfItem(atPath: path) else { return nil }
            number = (facts[.systemFileNumber] as? NSNumber)?.intValue
            size = (facts[.size] as? NSNumber)?.intValue
            date = facts[.modificationDate] as? Date
        }
    }
    private struct Input {
        let source: Data
        let prelude: String
        let libraries: Int
        let modules: [String: Data]
        let failed: Bool
    }

    private struct Baseline {
        let data: Data
        let document: Document
    }

    private static let compileStackSize = 16 << 20

    private final class CompileOutcome<Value> {
        var result: Result<Value, Error>?
    }

    private static func onCompileThread<Value>(_ compile: @escaping () throws -> Value) throws -> Value {
        let outcome = CompileOutcome<Value>()
        let done = DispatchSemaphore(value: 0)
        let thread = Thread {
            outcome.result = autoreleasepool { Result(catching: compile) }
            done.signal()
        }
        thread.name = "loom.checkout.compile"
        thread.stackSize = compileStackSize
        thread.qualityOfService = .userInitiated
        thread.start()
        done.wait()
        guard let result = outcome.result else { throw LoomCompilation.Failure(message: "the compile thread returned nothing", transient: true) }
        return try result.get()
    }

    private final class ModuleRecorder {
        private let lock = NSLock()
        private var loaded: [String: Data] = [:]

        func record(_ file: URL, _ bytes: Data) {
            lock.lock()
            loaded[file.path] = bytes
            lock.unlock()
        }

        var modules: [String: Data] {
            lock.lock()
            defer { lock.unlock() }
            return loaded
        }
    }

    public init(root: URL, prelude: String, preludePath: String? = nil, preludeFamiliesPath: String? = nil, libraries: LoomLibraries, readPrelude: @escaping () -> String? = { nil },
                librariesPath: String? = nil, readLibraries: @escaping () -> LoomLibraries? = { nil },
                readStrings: @escaping () -> [String: [String: String]]? = { nil }, tooling: LoomHostTooling = LoomHostProfile.current.tooling,
                debounce: TimeInterval = 0.15, longestDelay: TimeInterval = 1, checkoutCompiler: CheckoutCompiler? = nil) {
        self.checkoutCompiler = ProcessInfo.processInfo.environment["LOOM_SWIFT_COMPILER"] == "1" ? nil : checkoutCompiler
        self.root = Self.canonicalURL(root)
        self.tooling = tooling
        self.debounce = debounce
        self.longestDelay = max(debounce, longestDelay)
        self.bundledPrelude = prelude
        self.currentPrelude = prelude
        self.readPrelude = readPrelude
        let canonicalRoot = self.root
        let absolute = { (path: String) in canonicalRoot.appendingPathComponent(path).path }
        self.rules = LoomLiveRules(themePath: tooling.themeOverridePath.map(absolute), preludePath: preludePath.map(absolute),
                                   librariesPath: librariesPath.map(absolute), preludeFamiliesDirectory: preludeFamiliesPath.map { absolute($0) + "/" })
        self.readStrings = readStrings
        self.bundledLibraries = libraries
        self.currentLibraries = libraries
        self.readLibraries = readLibraries

        let directories = tooling.sourceDirectories.map { self.root.appendingPathComponent($0).path }
            .filter { FileManager.default.fileExists(atPath: $0) }
        events = LoomSourceEvents(directories, on: queue) { [weak self] in self?.received($0, rescan: $1) }
        queue.async { [weak self] in
            guard let self else { return }
            self.indexSources()
            self.reloadPrelude()
            if self.reloadLibraries() { self.reload(Set(self.registeredIDs).union(self.revisions.snapshotIDs)) }
            for id in self.revisions.observedIDs where id.hasPrefix(self.sourcePrefix) {
                self.revisions.notify(id: id)
            }
            self.reloadAppearance()
            if self.events == nil { self.startPolling() }
        }
    }

    public func sourceURL(for id: String) -> URL? { locked { paths[id] } }

    public func checkoutSource(for id: String) -> String? {
        sourceURL(for: id).flatMap(readSource).map { String(decoding: $0, as: UTF8.self) }
    }

    public func observeLibraries(_ handler: @escaping () -> Void) -> LoomLiveRevisions.Subscription {
        revisions.subscribe(id: librariesId, handler)
    }

    public func observeMocks(_ handler: @escaping () -> Void) -> LoomLiveRevisions.Subscription {
        revisions.subscribe(id: mocksId, handler)
    }

    public var openScreenIDs: [String] { revisions.observedIDs.filter { !$0.hasPrefix(".") }.sorted() }

    public func mockURL(for id: String) -> URL? {
        guard let source = sourceURL(for: id) else { return nil }
        let stem = source.deletingPathExtension()
        return ["mock.json", "mock.loom"].map { stem.appendingPathExtension($0) }.first { FileManager.default.fileExists(atPath: $0.path) }
    }

    private var registeredIDs: [String] { locked { Array(registered.keys) } }

    public func register(id: String, bundledSource: URL) {
        let added = locked {
            guard registered[id] == nil else { return false }
            registered[id] = bundledSource
            return true
        }
        if added { queue.async { [weak self] in self?.reload([id]) } }
    }

    public var liveAppearance: LoomUIContext.LiveAppearance { .init(theme: theme, observe: observeAppearance) }

    private func observeAppearance(_ handler: @escaping () -> Void) -> LoomLiveRevisions.Subscription {
        revisions.subscribe(id: appearanceId, handler)
    }

    public func localizationKeys(language: String) -> [String] { locked { strings[language].map { Array($0.keys) } ?? [] } }

    public func localized(_ key: String, language: String) -> String? { locked { strings[language]?[key] } }

    public func theme(_ base: LoomTheme) -> LoomTheme {
        let appearance = locked { self.appearance }
        var theme = base
        if let colors = appearance.colors {
            let overrides = colors.compactMapValues { value -> LoomColor? in
                let hex = value.dropFirst()
                guard value.hasPrefix("#"), hex.count == 6 || hex.count == 8, let rgba = UInt32(hex, radix: 16) else { return nil }
                return hex.count == 6 ? LoomTheme.rgb(rgba) : LoomTheme.rgb(rgba >> 8, CGFloat(rgba & 255) / 255)
            }
            theme.colors.merge(overrides) { _, edited in edited }
        }
        if let fonts = appearance.fonts {
            theme.fontSizes.merge(fonts.mapValues { ($0.size, $0.weight) }) { _, edited in edited }
        }
        return theme
    }

    private func reloadAppearance() {
        let next: Appearance?
        if let themeURL, FileManager.default.fileExists(atPath: themeURL.path) {
            next = (try? Data(contentsOf: themeURL)).flatMap { try? JSONDecoder().decode(Appearance.self, from: $0) }
        } else {
            next = Appearance()
        }
        let nextStrings = readStrings()
        lock.lock()
        let changed = (next.map { appearance != $0 } ?? false) || (nextStrings.map { strings != $0 } ?? false)
        if let next { appearance = next }
        if let nextStrings { strings = nextStrings }
        lock.unlock()
        if changed { revisions.notify(id: appearanceId) }
    }

    private static func canonicalURL(_ url: URL) -> URL {
        #if os(Windows)
        return url.standardizedFileURL.resolvingSymlinksInPath()
        #else
        guard let path = realpath(url.path, nil) else { return url.standardizedFileURL }
        defer { free(path) }
        return URL(fileURLWithPath: String(cString: path))
        #endif
    }

    private func indexSources() {
        let manager = FileManager.default
        let packages = root.appendingPathComponent("packages")
        let entries = (try? manager.contentsOfDirectory(at: packages, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        var indexed: [String: URL] = [:]
        var ambiguous = Set<String>()
        let corePrelude = rules.preludePath.map { Self.canonicalURL(URL(fileURLWithPath: $0)).path }
        for package in entries {
            let sources = package.appendingPathComponent("Sources")
            guard let files = manager.enumerator(at: sources, includingPropertiesForKeys: [.isRegularFileKey], options: [.skipsHiddenFiles]) else { continue }
            for case let file as URL in files where file.pathExtension == "loom" && !file.lastPathComponent.hasSuffix(".test.loom") && !file.lastPathComponent.hasSuffix(".mock.loom") && !rules.isPreludeFamily(file.path) && Self.canonicalURL(file).path != corePrelude {
                let id = file.deletingPathExtension().lastPathComponent
                if indexed.updateValue(file, forKey: id) != nil { ambiguous.insert(id) }
            }
        }
        for id in ambiguous { indexed[id] = nil }
        locked { paths = indexed }
    }

    private func startPolling() {
        let directory = tooling.localizationDirectory.map { root.appendingPathComponent($0) }
        let localizations = directory.flatMap { try? FileManager.default.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil) } ?? []
        let families = rules.preludeFamiliesDirectory.map { directory in
            ((try? FileManager.default.contentsOfDirectory(atPath: directory)) ?? []).filter { LoomLiveRules.hasSuffix($0, ".loom") }.sorted().map { directory + $0 }
        } ?? []
        let strings: [String] = localizations.filter { $0.pathExtension == "lproj" }.map { $0.appendingPathComponent("Localizable.strings").path }
        let sharedPaths = [rules.themePath, rules.preludePath].compactMap { $0 } + families + [rules.librariesPath].compactMap { $0 } + strings
        keepPolling(sharedPaths)
    }

    private func keepPolling(_ sharedPaths: [String]) {
        let start = DispatchTime.now()
        poll(sharedPaths: sharedPaths)
        let spent = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e9
        queue.asyncAfter(deadline: .now() + max(0.1, spent * 20)) { [weak self] in self?.keepPolling(sharedPaths) }
    }

    private func poll(sharedPaths: [String]) {
        let watched = revisions.observedIDs.filter { $0.hasPrefix(sourcePrefix) }.map { String($0.dropFirst(sourcePrefix.count)) }
        let sources = locked { Set(registered.keys).union(watched).compactMap { paths[$0] } }
        let directories = Set(sources.lazy.filter { path in
            self.previousInputs[path.deletingPathExtension().lastPathComponent].map { LoomCompilation.mayImportModules(String(decoding: $0.source, as: UTF8.self)) } == true
        }.map { $0.deletingLastPathComponent() })
        let modules = directories.flatMap { directory -> [String] in
            let files = FileManager.default.enumerator(at: directory, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])
            return files?.compactMap { ($0 as? URL).flatMap { $0.pathExtension == "loom" ? $0.path : nil } } ?? []
        }
        var next: [String: FileStamp] = [:]
        for path in Set(sharedPaths + sources.map(\.path) + modules) { next[path] = FileStamp(path) }
        let changes = Set(next.keys).union(polledFiles.keys).filter { next[$0] != polledFiles[$0] }
        polledFiles = next
        if !changes.isEmpty { received(Array(changes), rescan: false) }
    }

    package func compilations(of id: String) -> Int {
        queue.sync { compileCounts[id, default: 0] }
    }

    package func deliver(_ changedPaths: [String], rescan: Bool) {
        queue.async { [weak self] in self?.received(changedPaths, rescan: rescan) }
    }

    private func received(_ changedPaths: [String], rescan: Bool) {
        let relevant = changedPaths.filter(rules.isWatched)
        guard rescan || !relevant.isEmpty else { return }
        pendingPaths.formUnion(relevant)
        pendingRescan = pendingRescan || rescan
        pendingFlush?.cancel()
        let now = DispatchTime.now()
        let first = pendingSince ?? now
        pendingSince = first
        let flush = DispatchWorkItem { [weak self] in self?.flushPending() }
        pendingFlush = flush
        queue.asyncAfter(deadline: min(now + debounce, first + longestDelay), execute: flush)
    }

    private func flushPending() {
        let paths = pendingPaths
        let rescan = pendingRescan
        pendingPaths = []
        pendingRescan = false
        pendingSince = nil
        pendingFlush = nil
        changed(paths, rescan: rescan)
    }

    private func reloadPrelude() {
        let next = readPrelude() ?? bundledPrelude
        lock.lock()
        let changed = currentPrelude != next
        currentPrelude = next
        lock.unlock()
        if changed { revisions.notify(id: preludeId) }
    }

    private func reloadLibraries() -> Bool {
        guard rules.librariesPath != nil, let next = readLibraries() else { return false }
        lock.lock()
        let changed = currentLibraries.libraries != next.libraries
        if changed {
            librariesAreBundled = next.libraries == bundledLibraries.libraries
            currentLibraries = librariesAreBundled ? bundledLibraries : next
            librariesRevision += 1
        }
        lock.unlock()
        if changed { revisions.notify(id: librariesId) }
        return changed
    }

    private func changed(_ changedPaths: Set<String>, rescan: Bool) {
        let change = LoomLiveChange(changedPaths, rescan: rescan, rules: rules)
        if change.reloadsPrelude { reloadPrelude() }
        let librariesChanged = change.reloadsLibraries && reloadLibraries()
        if change.reloadsAppearance { reloadAppearance() }
        if change.reloadsMocks { revisions.notify(id: mocksId) }

        let (registeredIDs, indexed) = locked { (Set(registered.keys), paths) }
        let ids = registeredIDs.union(revisions.snapshotIDs)
        if change.needsIndex(Set(indexed.values.map(\.path))) { indexSources() }
        let location = { (id: String) in self.sourceURL(for: id) ?? indexed[id] }
        let sourceIds = change.sourceIDs(location: location)
        let dependents = ids.filter { id in
            guard let input = previousInputs[id], LoomCompilation.mayImportModules(String(decoding: input.source, as: UTF8.self)),
                  let source = location(id) else { return false }
            return change.touchesImports(of: source)
        }
        for id in revisions.observedIDs where id.hasPrefix(sourcePrefix) {
            let sourceId = String(id.dropFirst(sourcePrefix.count))
            guard rescan || sourceIds.contains(sourceId) else { continue }
            let bytes = sourceURL(for: sourceId).flatMap(readSource)
            guard bytes == nil || notifiedSources[sourceId] != bytes else { continue }
            notifiedSources[sourceId] = bytes
            revisions.notify(id: id)
        }
        let next = change.recompiles(known: ids, sourceIDs: sourceIds, dependents: dependents, librariesChanged: librariesChanged)
        reload(next.ids, retryingFailures: next.retryingFailures)
    }

    private func readSource(_ path: URL) -> Data? {
        let file = Self.canonicalURL(path)
        guard file.path.hasPrefix(root.path + "/"),
              let info = try? file.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
              info.isRegularFile == true, let bytes = info.fileSize, bytes <= 1_048_576,
              let data = try? Data(contentsOf: file), data.count <= 1_048_576 else { return nil }
        return data
    }

    private func reload(_ ids: Set<String>, retryingFailures: Set<String> = []) {
        guard !ids.isEmpty else { return }
        let prelude = self.prelude
        let (libraries, librariesRevision, compilesInProcess) = locked {
            (currentLibraries, self.librariesRevision, !librariesAreBundled || serviceRefused)
        }
        let observed = revisions.observedIDs
        for id in ids.intersection(observed).sorted() + ids.subtracting(observed).sorted() {
            let path = sourceURL(for: id)
            let bundled = locked { registered[id] }
            let hasSnapshot = revisions.snapshot(for: id)?.hasDocument == true
            guard let path, FileManager.default.fileExists(atPath: path.path) else {
                previousInputs[id] = nil
                if hasSnapshot { revisions.publish(id: id, document: nil) }
                continue
            }
            guard let data = readSource(path) else { continue }
            if let previous = previousInputs[id], previous.source == data, previous.prelude == prelude, previous.libraries == librariesRevision,
               !(previous.failed && retryingFailures.contains(id)), currentModules(previous.modules) == previous.modules {
                continue
            }
            let source = String(decoding: data, as: UTF8.self)
            if prelude == bundledPrelude, let bundled, data == (try? Data(contentsOf: bundled)), let modules = bundledModules(of: source, at: path, bundled: bundled) {
                previousInputs[id] = Input(source: data, prelude: prelude, libraries: librariesRevision, modules: modules, failed: false)
                if hasSnapshot { revisions.publish(id: id, document: nil) }
                continue
            }
            let recorder = ModuleRecorder()
            do {
                compileCounts[id, default: 0] += 1
                let modules = LoomModules.fileResolver(root: path.deletingLastPathComponent(), validate: recorder.record)
                let sourceID = Self.canonicalURL(path).path
                let inProcess = {
                    try Self.onCompileThread { try LoomCompilation.inProcess(source, prelude: prelude, libraries: libraries, trust: .app, modules: modules, sourceID: sourceID).document }
                }
                let document: Document
                if let checkoutCompiler {
                    document = try Self.onCompileThread {
                        try self.compileCheckout(checkoutCompiler, source: source, id: sourceID, prelude: prelude, libraries: libraries, revision: librariesRevision, modules: modules)
                    }
                } else if compilesInProcess {
                    document = try inProcess()
                } else {
                    do {
                        document = try Self.onCompileThread { try LoomCompilation.document(source, prelude: prelude, libraries: libraries, trust: .app, modules: modules, sourceID: sourceID) }
                    } catch let failure as LoomCompilation.Failure where failure.transient {
                        locked { serviceRefused = true }
                        NSLog("Loom checkout %@: compiling in-process, the compile service failed: %@", id, failure.message)
                        document = try inProcess()
                    }
                }
                if let bundled, let baseline = baseline(id: id, bundledSource: bundled) {
                    if let problem = LoomScreenResolver.contractViolation(document, against: baseline) { throw LoomOverrideError(problem) }
                    if baseline.meta["sensitive"]?.isTruthy == true, document.meta["sensitive"]?.isTruthy != true {
                        throw LoomOverrideError("the bundled document requires sensitive metadata")
                    }
                }
                previousInputs[id] = Input(source: data, prelude: prelude, libraries: librariesRevision, modules: recorder.modules, failed: false)
                revisions.publish(id: id, compiled: document.encoded())
            } catch {
                NSLog("Loom checkout %@: %@", id, String(describing: error))
                if let failure = error as? LoomCompilation.Failure, failure.transient {
                    previousInputs[id] = nil
                } else {
                    previousInputs[id] = Input(source: data, prelude: prelude, libraries: librariesRevision, modules: recorder.modules, failed: true)
                }
            }
        }
    }

    private func bundledModules(of source: String, at path: URL, bundled: URL) -> [String: Data]? {
        guard LoomCompilation.mayImportModules(source) else { return [:] }
        let root = path.deletingLastPathComponent(), built = bundled.deletingLastPathComponent(), prefix = root.resolvedFile.path + "/", recorder = ModuleRecorder()
        let resolver = LoomModules.fileResolver(root: root, validate: recorder.record)
        guard (try? Self.onCompileThread { try LoomCompiler.loadsOnlyModules(source, sourceID: Self.canonicalURL(path).path, resolver: resolver) }) == true else { return nil }
        let modules = recorder.modules
        return modules.allSatisfy { file, bytes in bytes == (try? Data(contentsOf: built.appendingPathComponent(String(file.dropFirst(prefix.count))))) } ? modules : nil
    }

    private func currentModules(_ recorded: [String: Data]) -> [String: Data] {
        var current: [String: Data] = [:]
        for path in recorded.keys {
            if let bytes = try? Data(contentsOf: URL(fileURLWithPath: path)) { current[path] = bytes }
        }
        return current
    }

    private func baseline(id: String, bundledSource: URL) -> Document? {
        guard let data = try? Data(contentsOf: bundledSource.deletingPathExtension().appendingPathExtension("loomb")) else {
            baselines[id] = nil
            return nil
        }
        if let cached = baselines[id], cached.data == data { return cached.document }
        guard let document = try? Document(data: data, limits: .bundled) else {
            baselines[id] = nil
            return nil
        }
        baselines[id] = Baseline(data: data, document: document)
        return document
    }
}
#endif


import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
import LoomRenderer

private final class ScreenOrigin {
    let options: Options
    let cache: Screen.Cache?
    let scenario: Scenario?
    let steps: [Options.Step]
    let mock: Mock

    init(_ options: Options, _ cache: Screen.Cache?, _ scenario: Scenario, _ mock: Mock) throws {
        (self.options, self.cache, self.mock) = (options, cache, mock)
        self.scenario = options.watch ? scenario : nil
        steps = options.isFixture ? try scenario.steps() : []
    }
}

extension Screen {
    struct Fixture {
        let document: Document
        let scenario: Scenario
        let registry: LoomLibraries
        let libraries: (LoomLibraries) -> LoomLibraries
        let prepare: (LoomRustSession) -> Void
        var diagnostics: LoomDiagnostics? = nil
        var profiler: LoomProfiler? = nil
        var keepsSizeSlots = false
        var moves = false

        var probe: Probe { Probe(libraries: libraries, prepare: prepare, diagnostics: diagnostics, profiler: profiler, keepsSizeSlots: keepsSizeSlots, moves: moves) }
    }

    fileprivate struct Compiled {
        let path, source, prelude, host: String
        let libraries: LoomLibraries
        let modules: [(String, String?, LoomModuleSource)]
        let resources: [(String, String?)]
        let files: Set<String>
        let document: Document
    }

    final class Cache {
        fileprivate var last: Compiled?
        var files: Set<String> = []

        init(_ other: Cache? = nil) { (last, files) = (other?.last, other?.files ?? []) }
    }

    private var loaded: ScreenOrigin? { origin as? ScreenOrigin }
    var options: Options? { loaded?.options }
    var cache: Cache? { loaded?.cache }
    var fixtureSteps: [Options.Step] { loaded?.steps ?? [] }

    static func load(_ options: Options, prelude: Prelude, cache: Cache?) throws -> Document {
        guard let url = options.screen else { throw Failure(Options.usage) }
        let path = LoomScreenBuild.sourceFile(url).path
        do {
            return try compile(url, prelude: prelude, cache: cache)
        } catch let error as CompileError {
            throw Failure("\(error.file ?? path):\(error.line):\(error.column): \(error.message)")
        } catch {
            throw Failure("\(path): \(error.localizedDescription)")
        }
    }

    static func compile(_ url: URL, prelude: Prelude, source text: String? = nil, registry: LoomLibraries? = nil, cache: Cache? = nil) throws -> Document {
        let source = try text ?? String(contentsOf: url, encoding: .utf8)
        let file = LoomScreenBuild.sourceFile(url)
        let folder = file.deletingLastPathComponent()
        let libraries = registry ?? prelude.libraries
        let svg = LoomSVG.fileResolver(base: folder)
        let root = LoomScreenBuild.moduleRoot(from: folder)
        let files = LoomScreenBuild.moduleFiles(root: root)
        if let hit = cache?.last, hit.path.utf8.elementsEqual(file.path.utf8),
           hit.source.utf8.elementsEqual(source.utf8), hit.prelude.utf8.elementsEqual(prelude.text.utf8),
           hit.libraries === libraries, hit.host.utf8.elementsEqual(LoomHostModules.source.utf8),
           hit.modules.allSatisfy({ path, importer, old in
               guard let now = try? files(path, importer) else { return false }
               return old.id.utf8.elementsEqual(now.id.utf8) && old.text.utf8.elementsEqual(now.text.utf8)
           }), hit.resources.allSatisfy({ name, old in
               let now = svg(name)
               if let old, let now { return old.utf8.elementsEqual(now.utf8) }
               return old == nil && now == nil
           }) {
            cache?.files = hit.files
            return hit.document
        }
        var modules: [(String, String?, LoomModuleSource)] = []
        var resources: [(String, String?)] = []
        var read: Set<String> = []
        defer { cache?.files = read }
        let document = try LoomCompiler.compile(source, prelude: prelude.source.prepared.get(), libraries: libraries,
                                                 resources: { name in
            let value = svg(name)
            read.insert(folder.appendingPathComponent(name).path)
            resources.append((name, value))
            return value
        }, modules: { path, importer in
            read.insert(LoomScreenBuild.moduleFile(path, importedBy: importer, root: root).path)
            let value = try files(path, importer)
            modules.append((path, importer, value))
            return value
        }, sourceID: file.path)
        cache?.last = Compiled(path: file.path, source: source, prelude: prelude.text, host: LoomHostModules.source,
                               libraries: libraries, modules: modules, resources: resources, files: read,
                               document: document)
        return document
    }

    convenience init(_ options: Options, state extra: [String: Value] = [:], host: ScreenLibraries? = nil, fixture: Fixture? = nil, cache: Cache? = nil) throws {
        guard let screenURL = options.screen else { throw Failure(Options.usage) }
        let cache = cache ?? (options.watch ? Cache() : nil)
        let prelude = try Prelude.cached(options.prelude, refresh: cache != nil)
        let scenario = try fixture?.scenario ?? Scenario(options.mock, name: options.scenario)
        let theme = try Self.palette(options, mockTheme: scenario.theme)
        let images = try Images(icons: options.icons, media: options.media)
        let environment = try Environment(options.strings)
        for (key, value) in scenario.strings { environment.strings[key] = value.text }
        var document = try fixture?.document ?? Self.load(options, prelude: prelude, cache: cache), registry = fixture?.registry ?? prelude.libraries
        #if LOOM_PORTABLE
        if fixture == nil, let folder = options.overrides {
            let served = UserScreens.serve(screenURL.deletingPathExtension().lastPathComponent, bundled: document, from: screenURL, prelude: prelude, in: folder)
            (document, registry) = (served.document, served.libraries)
        }
        #endif
        images.prepare(document.constantImageNames)
        let clock = Clock(), mock = Mock(scenario.libraries, clock: clock)
        registry = clock.install(in: registry, for: document)
        var parts = Parts(document: document, title: options.title ?? (document.title.isEmpty ? screenURL.deletingPathExtension().lastPathComponent : document.title),
                          size: options.size ?? Self.size(scenario, document, isFixture: options.isFixture), theme: theme, images: images, environment: environment,
                          libraries: fixture == nil ? (host ?? mock).libraries(registry, for: document) : registry, clock: clock)
        parts.state = scenario.state.merging(extra) { $1 }
        parts.updates = options.isFixture ? [:] : scenario.update
        (parts.rightToLeft, parts.background) = (scenario.rightToLeft, options.background)
        parts.chosenTheme = { try Self.palette(options, mockTheme: scenario.theme) }
        (parts.nativeControls, parts.isFixture, parts.probe) = (prelude.nativeControls, options.isFixture, fixture?.probe)
        #if !LOOM_ANDROID_DEMO
        parts.models = options.models
        #endif
        #if LOOM_PORTABLE
        parts.sounds = options.sounds
        #endif
        parts.origin = try ScreenOrigin(options, cache, scenario, mock)
        self.init(parts)
    }

    private static func size(_ scenario: Scenario, _ document: Document, isFixture: Bool) -> CGSize {
        func side(_ name: String, _ chosen: Double?, _ usual: Double) -> Double {
            chosen ?? (isFixture ? document.meta[name]?.asDouble.flatMap { (1...2048).contains($0) ? $0 : nil } : nil) ?? usual
        }
        return CGSize(width: side("width", scenario.width, isFixture ? 400 : 420), height: side("height", scenario.height, 700))
    }

    private static func palette(_ options: Options, mockTheme: String?) throws -> Palette {
        if SystemTheme.isDark, let dark = try? Palette(file: options.theme, name: options.resolvedTheme(mockTheme: mockTheme, systemIsDark: true)) { return dark }
        return try Palette(file: options.theme, name: options.resolvedTheme(mockTheme: mockTheme))
    }

    #if LOOM_PORTABLE
    func shows(_ other: Screen) -> Bool {
        document == other.document && themeIdentity == other.themeIdentity && environment.strings == other.environment.strings && loaded?.scenario == other.loaded?.scenario
    }

    func continues(_ old: Screen) {
        resume(Carried(old), except: Set(loaded?.scenario?.edits(since: old.loaded?.scenario ?? Scenario()) ?? []))
    }
    #endif
}

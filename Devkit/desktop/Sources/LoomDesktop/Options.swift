import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
import LoomRenderer
#if !LOOM_ANDROID_DEMO
import protocol LoomUI.LoomModelAssetSource
#endif

struct Options {
    struct HelpRequested: Error {}

    enum Step {
        case click(Double, Double), tap(String), select(CGPoint, CGPoint, clicks: UInt32), menu(Double, Double), hover(Double, Double), scroll(Double, Double, Double, Double), swipe(Double, Double, Double), pinch(Double, Double, Double), type(String), key(String), keyDown(String), keyUp(String), preedit(String, UInt32, UInt32), commit(String), files(Double, Double, [String], released: Bool), mouse(UInt32, Double, Double), wait(Double), handle(String, [Value]), fill(String, String), scrollFirst(Double)
    }

    #if LOOM_CAPTURE && LOOM_PORTABLE
    static let testUsage = """

           LoomDesktop screen.loom --drive [--scenario name] [--prelude prelude.loom] [--strings file.strings] [--scale n]
           LoomDesktop --test screen.loom|name.test.loom|folder [--filter substring] [--scenario name] [--prelude prelude.loom] [--strings file.strings]
           LoomDesktop screen.loom --inspect [--element id] [--question why] [--scenario name] [--prelude prelude.loom] [--width n] [--tokens n]
           LoomDesktop screen.loom --query "kind=text and truncated" [--scenario name] [--prelude prelude.loom] [--width n] [--tokens n]
           LoomDesktop screen.loom --validate [--scenario name] [--prelude prelude.loom] [--width n] [--inset n]
           LoomDesktop screen.loom --journal out.json [--scenario name] [--prelude prelude.loom]
           LoomDesktop screen.loom --profile [--scenario name] [--prelude prelude.loom] [--top n]
           LoomDesktop screen.loom --budget [--scenario name] [--prelude prelude.loom]
           LoomDesktop --contract-test contracts.json [--component name] [--prelude prelude.loom] [--reference ref.loom]
           LoomDesktop screen.loom --record [--scenario name] [--prelude prelude.loom] [--width n] [--step n] [--element id] [--anonymize]
           LoomDesktop screen.loom --previews '<JSON variants>' [--out out.png] [--prelude prelude.loom]
           LoomDesktop --previews '<JSON variants>' --component name --contracts contracts.json [--out out.png] [--prelude prelude.loom]
    """
    #else
    static let testUsage = ""
    #endif

    #if LOOM_ANDROID_DEMO
    private static let modelsUsage = ""
    #else
    private static let modelsUsage = " [--models file.json]"
    #endif

    #if LOOM_PORTABLE
    private static let filesUsage = " [--sounds file.json|folder] [--overrides folder]"
    private static let watchUsage = " [--watch]"
    private static let spellUsage = """

           LoomDesktop --spell text
    """
    #else
    private static let filesUsage = ""
    private static let watchUsage = ""
    private static let spellUsage = ""
    #endif

    static let usage = """
    usage: LoomDesktop [screen.loom] [--mock file.json] [--prelude prelude.loom] [--scenario name] [--theme file.json[:name]]
                       [--icons folder|set.lvt] [--strings file.strings] [--media file.json]\(modelsUsage)\(filesUsage) [--size WxH] [--min-size WxH] [--place file.json] [--scale n] [--verbose] [--fixture]\(watchUsage)
                       [--shot out.png] [--element id] [--tree out.json] [--click x,y] [--tap id] [--menu x,y] [--hover x,y] [--scroll x,y,dx,dy] [--type text] [--key name]
                       [--key-down name] [--key-up name]
                       [--preedit text[@start,end]] [--commit text] [--drag x,y,path[,path]] [--drop x,y,path[,path]]
                       [--select x,y,x,y,clicks] [--swipe x,y,dx] [--pinch x,y,scale] [--wait seconds] [--glass gpui|flat]
                       [--mouse-down x,y] [--mouse-drag x,y] [--mouse-up x,y]
                       [--bench scenario --json out.json] [--frames 240]

           LoomDesktop screen.loom --check [--data mock,none,one,many] [--steps open,scroll,resize,close] [--find rows-jump,needless-drawing] [--pictures new-directory] [--json report.json]
               (close has no frames of its own yet: the screen is released at the end of every run)
    """ + testUsage + spellUsage

    let screen: URL?
    var tests: URL?
    var filter: String?
    var drive = false
    var inspect = false
    var question: String?
    var query: String?
    var validate = false
    var check = false
    var checkData: [String]?
    var checkSteps: [String]?
    var checkKinds: [String]?
    var checkPictures: URL?
    var journal: URL?
    var profile = false
    var top: Int?
    var budget = false
    var contractTest: URL?
    var component: String?
    var reference: URL?
    var record = false
    var step: Int?
    var anonymize = false
    var previews: String?
    var contracts: URL?
    var out: URL?
    var width: Double?
    var inset: Double?
    var tokens: Int?
    var mock: URL?
    var prelude: URL?
    var scenario: String?
    var theme: URL?
    private var screenThemeName: String?
    private var explicitThemeName: String?
    var icons: URL?
    var strings: URL?
    var media: URL?
    #if !LOOM_ANDROID_DEMO
    var models: LoomModelAssetSource?
    #endif
    #if LOOM_PORTABLE
    var sounds: SoundFiles?
    var overrides: URL?
    #endif
    var size: CGSize?
    private(set) var hasExplicitSize = false
    var minimumSize: CGSize?
    var place: URL?
    var scale = 2.0
    var shot: String?
    var element: String?
    var tree: URL?
    var steps: [Step] = []
    var verbose = false
    var isFixture = false
    var watch = false
    var bench: String?
    var spell: String?
    var glass: GlassBackend?
    var report: URL?
    var frames = 240
    var background: String?
    var title: String?
    let home: Bool

    private static func start() -> URL? {
        guard var base = Bundle.main.executableURL.map({ LoomScreenBuild.sourceFile($0).deletingLastPathComponent() }) else { return nil }
        while base.pathComponents.count > 1 {
            let page = base.appendingPathComponent("demo/home.loom")
            if FileManager.default.fileExists(atPath: page.path) { return page }
            base.deleteLastPathComponent()
        }
        return nil
    }

    static func defaults(_ file: URL) throws -> [String: Defaults] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [:] }
        return try JSONDecoder().decode([String: Defaults].self, from: Data(contentsOf: file))
    }

    func resolvedTheme(mockTheme: String?, systemIsDark: Bool = false) -> String {
        explicitThemeName ?? (mockTheme == "dark" ? "Night" : mockTheme == "light" ? "Day" : screenThemeName ?? (mockTheme == nil && systemIsDark ? "Night" : "Day"))
    }

    var followsSystem: Bool { shot == nil && bench == nil && tests == nil && !inspect && query == nil && !validate && journal == nil && !profile && !budget && contractTest == nil && !record && previews == nil }

    struct Defaults: Decodable {
        let title: String?
        let mock: String?
        let scenario: String?
        let theme: String?
        let background: String?
        let width: Double?
        let height: Double?
    }

    init(_ arguments: [String], opensScreen: Bool = true) throws {
        var screen: String?
        var seenOptions: [String] = []
        var rest = arguments[...]
        func numbers(_ text: String, _ count: Int, _ name: String) throws -> [Double] {
            let parts = text.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "," || $0 == "x" })
            let invalid = Failure("\(name) needs \(count) numbers")
            guard parts.count == count else { throw invalid }
            return try parts.map {
                guard let value = Double($0), value.isFinite else { throw invalid }
                return value
            }
        }
        while let argument = rest.popFirst() {
            guard argument.hasPrefix("--") else {
                guard screen == nil else { throw Failure("one screen only\n" + Self.usage) }
                screen = argument
                continue
            }
            if argument == "--help" { throw HelpRequested() }
            if argument == "--verbose" {
                verbose = true
                continue
            }
            seenOptions.append(argument)
            switch argument {
            case "--fixture": isFixture = true; continue
            case "--check": check = true; continue
            #if LOOM_PORTABLE
            case "--watch": watch = true; continue
            #else
            case "--watch": throw Failure("--watch is only available on Linux and Windows")
            #endif
            #if LOOM_CAPTURE && LOOM_PORTABLE
            case "--drive": drive = true; continue
            case "--inspect": inspect = true; continue
            case "--validate": validate = true; continue
            case "--profile": profile = true; continue
            case "--budget": budget = true; continue
            case "--record": record = true; continue
            case "--anonymize": anonymize = true; continue
            #endif
            default: break
            }

            guard let value = rest.popFirst() else { throw Failure("\(argument) needs a value\n" + Self.usage) }
            switch argument {
            #if LOOM_CAPTURE && LOOM_PORTABLE
            case "--test":
                guard tests == nil else { throw Failure("--test takes one path") }
                tests = URL(fileURLWithPath: value)
            case "--filter": filter = value
            case "--question":
                guard question == nil else { throw Failure("--question takes one value") }
                question = value
            case "--query":
                guard query == nil else { throw Failure("--query takes one predicate") }
                query = value
            case "--journal":
                guard journal == nil else { throw Failure("--journal takes one path") }
                journal = URL(fileURLWithPath: value)
            case "--top":
                guard let count = Int(value), count > 0 else { throw Failure("--top needs a positive integer") }
                top = count
            case "--contract-test":
                guard contractTest == nil else { throw Failure("--contract-test takes one path") }
                contractTest = URL(fileURLWithPath: value)
            case "--component":
                guard component == nil else { throw Failure("--component takes one name") }
                component = value
            case "--reference":
                guard reference == nil else { throw Failure("--reference takes one path") }
                reference = URL(fileURLWithPath: value)
            case "--step":
                guard let index = Int(value) else { throw Failure("--step needs an integer") }
                step = index
            case "--previews":
                guard previews == nil else { throw Failure("--previews takes one JSON value or path") }
                previews = value
            case "--contracts":
                guard contracts == nil else { throw Failure("--contracts takes one path") }
                contracts = URL(fileURLWithPath: value)
            case "--out":
                guard out == nil else { throw Failure("--out takes one path") }
                out = URL(fileURLWithPath: value)
            case "--width":
                let value = try numbers(value, 1, argument)[0]
                guard (1...4096).contains(value) else { throw Failure("--width must be 1...4096") }
                width = value
            case "--inset":
                let value = try numbers(value, 1, argument)[0]
                guard (0...1024).contains(value) else { throw Failure("--inset must be 0...1024") }
                inset = value
            case "--tokens":
                guard let count = Int(value), count > 0 else { throw Failure("--tokens needs a positive integer") }
                tokens = count
            #endif
            case "--pictures": checkPictures = URL(fileURLWithPath: value, isDirectory: true)
            case "--data": checkData = value.split(separator: ",").map(String.init)
            case "--steps": checkSteps = value.split(separator: ",").map(String.init)
            case "--find": checkKinds = value.split(separator: ",").map(String.init)
            case "--mock": mock = URL(fileURLWithPath: value)
            case "--prelude": prelude = URL(fileURLWithPath: value)
            case "--scenario": scenario = value
            case "--theme":
                if let mark = value.range(of: ".json:", options: .caseInsensitive) {
                    theme = URL(fileURLWithPath: String(value[..<mark.upperBound].dropLast()))
                    explicitThemeName = String(value[mark.upperBound...])
                } else if value.lowercased().hasSuffix(".json") {
                    theme = URL(fileURLWithPath: value)
                } else {
                    explicitThemeName = value
                }
            case "--icons": icons = URL(fileURLWithPath: value)
            case "--strings": strings = URL(fileURLWithPath: value)
            case "--media": media = URL(fileURLWithPath: value)
            #if !LOOM_ANDROID_DEMO
            case "--models": models = try SceneModels(URL(fileURLWithPath: value))
            #endif
            #if LOOM_PORTABLE
            case "--sounds": sounds = try SoundFiles(URL(fileURLWithPath: value))
            case "--overrides":
                var isFolder: ObjCBool = false
                guard FileManager.default.fileExists(atPath: value, isDirectory: &isFolder), isFolder.boolValue else { throw Failure("--overrides needs a folder") }
                overrides = URL(fileURLWithPath: value)
            #endif
            case "--size":
                hasExplicitSize = true
                let v = try numbers(value, 2, argument)
                size = CGSize(width: v[0], height: v[1])
            case "--min-size":
                let v = try numbers(value, 2, argument)
                minimumSize = CGSize(width: v[0], height: v[1])
            case "--place": place = URL(fileURLWithPath: value)
            case "--scale": scale = try numbers(value, 1, argument)[0]
            case "--shot": shot = value
            case "--element": element = value
            case "--tree": tree = URL(fileURLWithPath: value)
            case "--click": let v = try numbers(value, 2, argument); steps.append(.click(v[0], v[1]))
            case "--tap": steps.append(.tap(value))
            case "--select": let v = try numbers(value, 5, argument); steps.append(.select(CGPoint(x: v[0], y: v[1]), CGPoint(x: v[2], y: v[3]), clicks: UInt32(max(1, min(3, v[4])))))
            case "--menu": let v = try numbers(value, 2, argument); steps.append(.menu(v[0], v[1]))
            case "--hover": let v = try numbers(value, 2, argument); steps.append(.hover(v[0], v[1]))
            case "--scroll": let v = try numbers(value, 4, argument); steps.append(.scroll(v[0], v[1], v[2], v[3]))
            case "--swipe": let v = try numbers(value, 3, argument); steps.append(.swipe(v[0], v[1], v[2]))
            case "--pinch": let v = try numbers(value, 3, argument); steps.append(.pinch(v[0], v[1], v[2]))
            case "--type": steps.append(.type(value))
            case "--key": steps.append(.key(value))
            case "--key-down": steps.append(.keyDown(value))
            case "--key-up": steps.append(.keyUp(value))
            case "--commit": steps.append(.commit(value))
            case "--preedit":
                steps.append(Self.preedit(value))
            case "--drag", "--drop":
                let parts = value.split(separator: ",", omittingEmptySubsequences: false).map(String.init)
                let paths = parts.dropFirst(2)
                guard !paths.isEmpty, !paths.contains("") else { throw Failure("\(argument) needs x,y,path") }
                guard paths.allSatisfy({ !$0.utf8.contains(10) }) else { throw Failure("\(argument) paths cannot contain newlines") }
                let v = try numbers(parts[0] + "," + parts[1], 2, argument)
                steps.append(.files(v[0], v[1], Array(paths), released: argument == "--drop"))
            case "--bench": bench = value
            #if LOOM_PORTABLE
            case "--spell": spell = value
            #endif
            case "--glass":
                guard let chosen = GlassBackend(rawValue: value) else { throw Failure("--glass needs gpui or flat") }
                glass = chosen
            case "--mouse-down", "--mouse-drag", "--mouse-up":
                let v = try numbers(value, 2, argument)
                steps.append(.mouse(argument == "--mouse-down" ? 1 : argument == "--mouse-drag" ? 3 : 2, v[0], v[1]))
            case "--json": report = URL(fileURLWithPath: value)
            case "--frames":
                guard let count = Int(value), count > 0 else { throw Failure("--frames needs a positive integer") }
                frames = count
            case "--wait": steps.append(.wait(try numbers(value, 1, argument)[0]))
            default: throw Failure("unknown option \(argument)\n" + Self.usage)
            }
        }
        if spell != nil {
            guard screen == nil, seenOptions == ["--spell"] else { throw Failure("--spell takes one text and no other option") }
            home = false
            self.screen = nil
            return
        }
        if tests != nil {
            if let otherOption = seenOptions.first(where: { !["--test", "--filter", "--prelude", "--scenario", "--strings"].contains($0) }) {
                throw Failure("--test cannot be combined with \(otherOption)")
            }
            guard screen == nil else { throw Failure("--test takes one path") }
            home = false
            self.screen = nil
            return
        }
        guard filter == nil else { throw Failure("--filter requires --test") }
        if contractTest != nil {
            if let otherOption = seenOptions.first(where: { !["--contract-test", "--component", "--prelude", "--reference"].contains($0) }) {
                throw Failure("--contract-test cannot be combined with \(otherOption)")
            }
            guard screen == nil else { throw Failure("--contract-test takes one path") }
            home = false
            self.screen = nil
            return
        }
        guard reference == nil else { throw Failure("--reference requires --contract-test") }
        if previews != nil {
            if let otherOption = seenOptions.first(where: { !["--previews", "--out", "--prelude", "--component", "--contracts"].contains($0) }) {
                throw Failure("--previews cannot be combined with \(otherOption)")
            }
            if contracts != nil || component != nil {
                guard contracts != nil, component != nil else { throw Failure("--component with --previews requires --contracts") }
                guard screen == nil else { throw Failure("--previews takes a screen or --component, not both") }
                home = false
                self.screen = nil
                return
            }
            guard screen != nil else { throw Failure("--previews requires a screen or --component with --contracts") }
        }
        guard component == nil else { throw Failure("--component requires --contract-test or --previews") }
        guard contracts == nil else { throw Failure("--contracts requires --previews") }
        guard out == nil || previews != nil else { throw Failure("--out requires --previews") }
        let toolMode = drive || inspect || query != nil || validate || journal != nil || profile || budget || record || previews != nil
        if check {
            let allowed = ["--check", "--data", "--steps", "--find", "--pictures", "--json", "--prelude", "--scenario", "--mock", "--size", "--scale", "--theme", "--strings", "--media", "--icons"]
            if let otherOption = seenOptions.first(where: { !allowed.contains($0) }) { throw Failure("--check cannot be combined with \(otherOption)") }
            guard screen != nil else { throw Failure("--check requires a screen") }
            if checkPictures != nil, explicitThemeName != nil { throw Failure("--pictures needs both Day and Night; pass a theme file without a name") }
            if let directory = checkPictures, let report {
                let parent = report.standardizedFileURL.deletingLastPathComponent()
                var isFolder: ObjCBool = false
                guard FileManager.default.fileExists(atPath: parent.path, isDirectory: &isFolder), isFolder.boolValue else {
                    throw Failure("--json needs an existing parent directory")
                }
                func canonical(_ url: URL) -> String {
                    let file = url.standardizedFileURL
                    return file.deletingLastPathComponent().resolvingSymlinksInPath().appendingPathComponent(file.lastPathComponent).path.lowercased()
                }
                let folder = canonical(directory), path = canonical(report)
                guard path != folder, !path.hasPrefix(folder + "/") else { throw Failure("--json must be outside the new picture directory") }
                guard !FileManager.default.fileExists(atPath: report.path) else { throw Failure("--pictures requires a new --json file") }
            }
        } else if checkData != nil || checkSteps != nil || checkKinds != nil || checkPictures != nil {
            throw Failure("--data, --steps, --find and --pictures require --check")
        } else if toolMode, previews == nil {
            let modes: [(String, [String])] = [
                ("--drive", ["--strings", "--scale", "--theme", "--icons", "--media"]),
                ("--inspect", ["--element", "--question", "--width", "--tokens"]),
                ("--query", ["--width", "--tokens"]), ("--validate", ["--width", "--inset"]),
                ("--journal", []), ("--profile", ["--top"]), ("--budget", []),
                ("--record", ["--width", "--step", "--element", "--anonymize"])
            ]
            for (mode, flags) in modes where seenOptions.contains(mode) {
                if let other = seenOptions.first(where: { !([mode, "--prelude", "--scenario"] + flags).contains($0) }) {
                    throw Failure("\(mode) cannot be combined with \(other)")
                }
                guard screen != nil else { throw Failure("\(mode) requires a screen") }
            }
            if drive, !(0.5...4).contains(scale) { throw Failure("--scale must be 0.5...4") }
        } else if previews != nil {
        } else {
            guard question == nil else { throw Failure("--question requires --inspect") }
            guard top == nil else { throw Failure("--top requires --profile") }
            guard step == nil else { throw Failure("--step requires --record") }
            guard !anonymize else { throw Failure("--anonymize requires --record") }
            guard tokens == nil else { throw Failure("--tokens requires --query or --inspect") }
            guard inset == nil else { throw Failure("--inset requires --validate") }
            guard width == nil else { throw Failure("--width requires --query, --validate, --inspect or --record") }
        }
        if element != nil, shot == nil, !inspect, !record { throw Failure("--element needs --shot") }
        if tree != nil, shot == nil { throw Failure("--tree needs --shot") }
        if watch, let other = shot != nil ? "--shot" : bench != nil ? "--bench" : nil { throw Failure("--watch cannot be combined with \(other)") }
        guard opensScreen else {
            guard screen == nil else { throw Failure("this program opens its own screens") }
            home = false
            self.screen = nil
            return
        }
        home = screen == nil && bench == nil
        if let screen {
            self.screen = URL(fileURLWithPath: screen)
        } else if bench != nil {
            self.screen = nil
            return
        } else {
            self.screen = Self.start()
        }
        guard let file = self.screen else { throw Failure(Self.usage) }
        let folder = file.deletingLastPathComponent()
        func find(_ name: String) -> URL? {
            var base = folder
            for _ in 0..<4 {
                for file in [base.appendingPathComponent(name), base.appendingPathComponent("assets/" + name)] where FileManager.default.fileExists(atPath: file.path) { return file }
                base.deleteLastPathComponent()
            }
            return nil
        }
        let beside = file.deletingPathExtension().appendingPathExtension("mock.json")
        let shared = folder.appendingPathComponent("desktop.json")
        if !toolMode, let own = try Self.defaults(shared)[file.deletingPathExtension().lastPathComponent] {
            title = own.title
            if mock == nil {
                if let name = own.mock, scenario == nil { mock = folder.appendingPathComponent(name) }
                scenario = scenario ?? own.scenario
            }
            background = own.background
            if theme == nil, explicitThemeName == nil, let name = own.theme { screenThemeName = name }
            if size == nil, let width = own.width, let height = own.height { size = CGSize(width: width, height: height) }
        }
        if !toolMode {
            for file in [beside, file.deletingPathExtension().appendingPathExtension("mock.loom")] where mock == nil && FileManager.default.fileExists(atPath: file.path) { mock = file }
        }
        prelude = prelude ?? find("prelude/prelude.loom") ?? find("prelude.loom")
        theme = theme ?? find("theme/themes.json")
        icons = icons ?? find("icons") ?? find("icons.lvt")
        strings = strings ?? find("Localizable.strings")
        media = media ?? find("media/media.json")
        #if LOOM_PORTABLE
        sounds = sounds ?? find("sounds/sounds.json").flatMap(SoundFiles.found)
        #endif
    }

    var files: [URL] {
        var files = [screen, mock, theme, strings].compactMap { $0 } + (prelude.map(Prelude.files) ?? [])
        #if LOOM_PORTABLE
        if let overrides, let screen { files += ["components.loom", screen.lastPathComponent].map(overrides.appendingPathComponent) }
        #endif
        return files
    }

    func sibling(_ name: String) throws -> Options? {
        guard let folder = screen?.deletingLastPathComponent(), Self.isScreenName(name) else { return nil }
        let file = folder.appendingPathComponent(name + ".loom")
        guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        var next = try Options([file.path])
        (next.prelude, next.theme, next.explicitThemeName) = (prelude, theme, explicitThemeName)
        (next.icons, next.strings, next.media, next.watch) = (icons, strings, media, watch)
        #if !LOOM_ANDROID_DEMO
        next.models = models
        #endif
        #if LOOM_PORTABLE
        next.sounds = sounds
        next.overrides = overrides
        #endif
        return next
    }

    private static func isScreenName(_ name: String) -> Bool {
        (1...96).contains(name.count) && !name.contains("..") && !name.hasPrefix(".") && name != "components" && !name.hasSuffix(".default")
            && name.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "._-".contains($0)) }
    }

    private static func preedit(_ value: String) -> Step {
        guard let mark = value.lastIndex(of: "@") else { return .preedit(value, .max, .max) }
        let offsets = value[value.index(after: mark)...].split(separator: ",", omittingEmptySubsequences: false)
        guard offsets.count == 2, let start = Double(offsets[0]), let end = Double(offsets[1]),
              start.isFinite, end.isFinite else { return .preedit(value, .max, .max) }
        let lower = UInt32(max(0, min(1_048_576, start)))
        let upper = UInt32(max(0, min(1_048_576, end)))
        return .preedit(String(value[..<mark]), lower, upper)
    }
}

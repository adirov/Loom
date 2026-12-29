import Foundation
import LoomCore

public enum LoomDocs {
    public static let index = ["start", "state", "language", "layout", "lists", "overlays", "input", "accessibility", "controls", "views", "text", "theme", "skins", "surface", "animation", "testing", "troubleshooting", "stdlib", "recipes", "screens", "agents", "metrics", "effect-metrics", "cost-metrics", "hosting", "hosting-surfaces", "hosting-editor", "hosting-windows", "specialised", "shaders", "physics", "scene3d", "glyphs3d", "emitters3d", "game", "audio"]
    public static let generatedTopics = ["prelude", "reference", "libraries"]
    public static let pages: [String] = {
        #if canImport(Darwin)
        let files = Set((LoomCompilerResources.bundle.urls(forResourcesWithExtension: "md", subdirectory: "Docs") ?? []).map { $0.deletingPathExtension().lastPathComponent })
        #else
        let directory = LoomCompilerResources.bundle.resourceURL?.appendingPathComponent("Docs")
        let listed = directory.flatMap { try? FileManager.default.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil) } ?? []
        let files = Set(listed.filter { $0.pathExtension == "md" }.map { $0.deletingPathExtension().lastPathComponent })
        #endif
        return index.filter { files.contains($0) } + files.subtracting(index).sorted()
    }()
    public static var topics: [String] { pages + generatedTopics + hostTopics }
    public static var hostTopics: [String] {
        LoomHostProfile.current.docTopics.filter { !pages.contains($0) && !generatedTopics.contains($0) }
    }

    public static func hostPage(_ topic: String) -> String? {
        guard hostTopics.contains(topic) else { return nil }
        return LoomHostProfile.current.doc(topic)
    }

    public struct HostVocabulary {
        public var colors: [String]
        public var fonts: [String]
        public var images: [String]
        public var capabilities: [String]

        public init(colors: [String] = [], fonts: [String] = [], images: [String] = [], capabilities: [String] = []) {
            self.colors = colors
            self.fonts = fonts
            self.images = images
            self.capabilities = capabilities
        }
    }

    public static func text(_ topic: String, prelude: String? = LoomHostProfile.current.prelude, components: String? = nil, host: HostVocabulary = HostVocabulary(), libraries: @autoclosure () -> LoomLibraries = LoomHostProfile.current.libraries()) -> String? {
        if topic == "reference" { return reference(prelude: prelude, components: components, host: host) }
        if topic == "libraries" { return librariesReference(libraries()) }
        if topic == "prelude" { return LoomHostProfile.current.preludeDocs }
        return page(topic) ?? hostPage(topic)
    }

    public static func page(_ topic: String) -> String? {
        guard pages.contains(topic), let root = LoomCompilerResources.bundle.resourceURL else { return nil }
        return try? String(contentsOf: root.appendingPathComponent("Docs/\(topic).md"), encoding: .utf8)
    }

    public static func librariesReference(_ libraries: LoomLibraries) -> String {
        var answer = Documentation.request("librariesReference", [.list(libraries.libraries.values.map { libraryRecord($0) })])
        return answer.text() ?? ""
    }

    public static func reference(prelude: String?, components: String?, host: HostVocabulary) -> String {
        let properties = PropKey.allCases.filter { !$0.isInternal }.map { String(describing: $0) }
        let aliases = PropKey.aliases.map { [$0.key, String(describing: $0.value)] }.flatMap { $0 }
        let functions = Builtin.allCases.filter { !$0.isInternal }.map { String(describing: $0) }
        let vocabulary = [LoomSyntax.views, properties, aliases, functions, LoomSyntax.lambdaFunctions, Array(LoomSyntax.keywords),
                          host.colors, host.fonts, host.images, host.capabilities]
        var answer = Documentation.request("reference", [.string(prelude ?? ""), .string(components ?? ""),
                                                          .list(vocabulary.map { .list($0.map(Value.string)) })])
        return answer.text() ?? ""
    }
}

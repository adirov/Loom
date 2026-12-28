public struct LoomThemeVocabulary {
    public var colors: Set<String>
    public var fonts: Set<String>

    public init<Colors: Sequence, Fonts: Sequence>(colors: Colors, fonts: Fonts) where Colors.Element == String, Fonts.Element == String {
        self.colors = Set(colors)
        self.fonts = Set(fonts)
    }
}

public struct LoomSkinLayer {
    public var id: String
    public var official: Bool
    public var components: [String: String]
    public var versions: [String: Int]

    public init(id: String, official: Bool, components: [String: String], versions: [String: Int]) {
        self.id = id
        self.official = official
        self.components = components
        self.versions = versions
    }
}

public struct LoomSkinComposition: Equatable {
    public var prelude: String
    public var protectedPrelude: String?
    public var failures: [String: String]
    public var implementations: [String: String]
    public var probes = 0
    public var preludeParses = 0
    public var bytes = 0
    public var steps = 0
    public var refusal: String?
}

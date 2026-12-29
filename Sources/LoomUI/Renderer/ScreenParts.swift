import Foundation
import LoomCompiler
import LoomCore
#if !LOOM_ANDROID_DEMO
import LoomUI
#endif

extension Screen {
    public struct Probe {
        var libraries: (LoomLibraries) -> LoomLibraries = { $0 }
        var prepare: (LoomRustSession) -> Void = { _ in }
        var diagnostics: LoomDiagnostics?
        var profiler: LoomProfiler?
        var keepsSizeSlots = false
        var moves = false

        public init(libraries: @escaping (LoomLibraries) -> LoomLibraries = { $0 }, prepare: @escaping (LoomRustSession) -> Void = { _ in }, diagnostics: LoomDiagnostics? = nil, profiler: LoomProfiler? = nil, keepsSizeSlots: Bool = false, moves: Bool = false) {
            (self.libraries, self.prepare, self.diagnostics, self.profiler, self.keepsSizeSlots, self.moves) = (libraries, prepare, diagnostics, profiler, keepsSizeSlots, moves)
        }
    }

    public struct Parts {
        let document: Document
        let title: String
        let size: CGSize
        let theme: Palette
        let images: Images
        let environment: Environment
        let libraries: LoomLibraries
        let clock: Clock
        var trust = LoomTrust.app
        public var state: [String: Value] = [:]
        public var updates: [String: Value] = [:]
        public var rightToLeft = false
        public var background: String?
        public var chosenTheme: (() throws -> Palette)?
        public var nativeControls: Set<NodeKind> = []
        public var isFixture = false
        public var probe: Probe?
        #if !LOOM_ANDROID_DEMO
        public var models: LoomModelAssetSource?
        public var sounds: LoomAudioAssetSource?
        #endif
        public var origin: AnyObject?

        public init(document: Document, title: String, size: CGSize, theme: Palette, images: Images, environment: Environment, libraries: LoomLibraries, clock: Clock) {
            (self.document, self.title, self.size, self.theme) = (document, title, size, theme)
            (self.images, self.environment, self.libraries, self.clock) = (images, environment, libraries, clock)
        }
    }
}

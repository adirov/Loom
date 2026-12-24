import LoomCore
import LoomGlassHosting

public struct LoomPlatformContext {
    public var makeNativeControl: LoomNativeControlFactory?
    public var previewNativeControl: LoomNativeControlPreview?
    public var makeGlass: LoomGlassFactory?
    public var makeGlassGroup: LoomGlassGroupFactory?
    public var textMenu: LoomTextMenuPresenter?

    public init() {}

    static func textSystem(theme: LoomTheme) -> LoomContextTextSystem? { TextSystem(theme: theme, hostTextRegistry: nil) }
}

public extension LoomUIContext {
    var makeNativeControl: LoomNativeControlFactory? {
        get { platform.makeNativeControl }
        set { platform.makeNativeControl = newValue }
    }

    var previewNativeControl: LoomNativeControlPreview? {
        get { platform.previewNativeControl }
        set { platform.previewNativeControl = newValue }
    }

    var makeGlass: LoomGlassFactory? {
        get { platform.makeGlass }
        set { platform.makeGlass = newValue }
    }

    var makeGlassGroup: LoomGlassGroupFactory? {
        get { platform.makeGlassGroup }
        set { platform.makeGlassGroup = newValue }
    }

    init(theme: LoomTheme, localize: @escaping (String) -> String, nativeControls: Set<NodeKind> = [], makeNativeControl: LoomNativeControlFactory?, measureNativeControl: LoomNativeControlMeasure? = nil) {
        self.init(theme: theme, localize: localize, nativeControls: nativeControls, measureNativeControl: measureNativeControl)
        self.makeNativeControl = makeNativeControl
    }
}

extension TextSystem: LoomContextTextSystem {}

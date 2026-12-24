#if LOOM_PORTABLE
public struct LoomPlatformContext {
    public var textMenu: LoomTextMenuPresenter?

    public init() {}

    static func textSystem(theme: LoomTheme) -> LoomContextTextSystem? { nil }
}
#endif

import LoomGeometry

public class LoomLayoutState {
    public let measurer: TextMeasurer
    public internal(set) final var measureCount = 0
    package internal(set) final var alternativeSwitchCount = 0
    public final var scale: CGFloat = 2, interfaceScale: CGFloat = 1
    public final var fractionalFrames = false
    public final var visibleResizeOnly = false, visibleReflowOnly = false
    public final var resizeMargin: CGFloat = 250
    public final var rightToLeft = false
    final var deferredResize: [Element] = []
    public final var holdsHiddenPages = false
    public final var hasDeferredResize: Bool { !deferredResize.isEmpty }
    public final var rowsResized = false
    public init(measurer: TextMeasurer) { self.measurer = measurer }
}

#if LOOM_NO_SWIFT_ENGINE
public typealias LoomHostLayout = LoomLayoutState
#else
public typealias LoomHostLayout = LayoutEngine
#endif

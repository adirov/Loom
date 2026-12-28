public struct LoomMetrics {
    public var lastFlush: Double = 0
    public var lastLayout: Double = 0
    public var lastRender: Double = 0
    public var elements = 0
    public var liveLayers = 0
    public var createdLayers = 0
    public var textLayouts = 0
    public var idleWork: Double = 0
    public var idleRealize: Double = 0
    public var idleLayout: Double = 0
    public var idleRender: Double = 0
    public var idlePasses = 0
    public var idleRenders = 0
    public var measures = 0
    public var evaluations = 0
}

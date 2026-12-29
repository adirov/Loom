public struct LoomListStamps {
    private let lists: [(list: Element, stamp: UInt32)]
    private let generation: Int

    public init(_ runtime: LoomRustSession) {
        lists = runtime.lazyForEaches.map { ($0, $0.styleStamp) }
        generation = runtime.lazyListGeneration
    }

    public func differ(in runtime: LoomRustSession) -> Bool {
        runtime.lazyListGeneration != generation || lists.contains { $0.list.styleStamp != $0.stamp }
    }
}

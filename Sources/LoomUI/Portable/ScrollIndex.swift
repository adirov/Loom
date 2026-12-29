import Foundation
import LoomCore

struct LoomScrollIndex {
    private struct Found { weak var element: Element? }
    private var found: [String: Found] = [:]
    private var missing: Set<String> = []
    private var generation = -1, firstGeneration = -1
    private weak var cachedFirst: Element?
    var live: ((String?) -> Element?)?

    mutating func reset() { self = LoomScrollIndex() }

    mutating func first(in runtime: LoomRuntime) -> Element? {
        if let live { return live(nil) }
        if firstGeneration == runtime.scrollTargetGeneration { return cachedFirst }
        var followsLayout = false
        let scroll = Self.find(in: runtime.root, id: nil, followsLayout: &followsLayout)
        cachedFirst = scroll; firstGeneration = followsLayout ? -1 : runtime.scrollTargetGeneration
        return scroll
    }

    mutating func scroll(id: String, in runtime: LoomRuntime, committed: Bool) -> Element? {
        if let live { return live(id) }
        if generation != runtime.scrollTargetGeneration {
            found.removeAll(keepingCapacity: true); missing.removeAll(keepingCapacity: true)
            generation = runtime.scrollTargetGeneration
        } else if let known = found[id] {
            if let element = known.element, element.style.id == id { return element }
        } else if missing.contains(id) { return nil }
        var followsLayout = false
        let scroll = Self.find(in: runtime.root, id: id, followsLayout: &followsLayout)
        if followsLayout { return scroll }
        if let scroll { found[id] = Found(element: scroll) } else if committed { missing.insert(id) }
        return scroll
    }

    private static func find(in element: Element, id: String?, followsLayout: inout Bool) -> Element? {
        if element.kind == .scroll, id == nil || element.style.id == id { return element }
        if element.kind == .fits { followsLayout = true }
        for child in element.children where element.hostsChosenAlternative(child) {
            if let scroll = find(in: child, id: id, followsLayout: &followsLayout) { return scroll }
        }
        return nil
    }
}

extension LoomView {
    public func firstScroll() -> Element? {
        prepareScrollLookup(); return scrollIndex.first(in: runtime)
    }

    public func heightOutside(_ scroll: any LoomScrollMetrics) -> CGFloat {
        #if os(macOS) && !LOOM_PORTABLE
        rustPage?.flushPendingSync()
        let height = rustPage?.laidOutSize?.height ?? bounds.height
        #else
        let height = bounds.height
        #endif
        return max(0, height - scroll.frame.height)
    }

    package var hostScrollInsets: (top: CGFloat, bottom: CGFloat)? {
        guard scrollInsets != nil || footerInset > 0 else { return nil }
        return (scrollInsets?.top ?? 0, (scrollInsets?.bottom ?? 0) + footerInset)
    }

    @discardableResult
    func applyScrollInsets(reset: Bool = false) -> Bool {
        guard let insets = hostScrollInsets ?? (reset ? (top: 0, bottom: 0) : nil),
              let scroll = scrollIndex.first(in: runtime), !scroll.hasStyleContentInsets else { return false }
        guard scroll.contentInsetTop != insets.top || scroll.contentInsetBottom != insets.bottom else { return false }
        (scroll.contentInsetTop, scroll.contentInsetBottom) = insets
        scroll.invalidateLayout()
        scroll.forEachDescendant { $0.touched = true }
        return true
    }
}

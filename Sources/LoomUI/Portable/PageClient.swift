import Foundation
import LoomCore

public extension LoomDocumentHost {
    var pageSession: any LoomStateSession { runtime }
    func value(of name: String) -> Value? { pageSession.value(of: name) }
    func set(_ name: String, _ value: Value) { pageSession.set(name, value) }
    func set(_ name: String, _ value: Value, animation: Double) { runtime.set(name, value, animation: animation) }
    @discardableResult func dispatch(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        pageSession.handle(name, arguments, directInput: directInput)
    }
}

public extension LoomView {
    func redactor() -> LoomRedactor { runtime.redactor() }
    func measurePage(in size: CGSize) -> CGSize { layoutEngine.size(runtime.root, size) }
    func layoutPage(in size: CGSize) -> CGSize {
        layoutEngine.layout(runtime.root, in: size)
        return runtime.root.frame.size
    }
    @discardableResult func dispatchTap(on element: Element, arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard let action = element.style.onTap else { return false }
        runtime.perform(action: action, on: element, arguments: arguments, directInput: directInput)
        return true
    }
    private func pageElement(id: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustPage?.isLive == true, let root = runtime.root { return element(id: id, within: root) }
        #endif
        return element(id: id)
    }
    func attachmentLayer(id: String) -> LoomPlatformLayer? { pageElement(id: id).flatMap(attachmentLayer(for:)) }

    func attachmentLayer(for element: Element) -> LoomPlatformLayer? {
        #if os(macOS) && !LOOM_PORTABLE
        if let rustPage, rustPage.isLive {
            if let pinned = rustPage.pinnedLayer(of: element) { return pinned }
            guard let layers = rustPage.layers(of: [element])[ObjectIdentifier(element)], layers.count == 1 else { return nil }
            return layers.first
        }
        #endif
        return layer(of: element)
    }

    func pageRect(id: String) -> CGRect? {
        guard let element = pageElement(id: id) else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        if rustPage?.isLive == true, let source = attachmentLayer(for: element), let layer, source.isDescendant(of: layer) {
            return layer.convert(source.bounds, from: source)
        }
        if rustPage?.isLive == true { wakeSwiftLayout(); return self.element(id: id).map(rect(of:)) }
        #endif
        return rect(of: element)
    }

    func hasDrawing(in element: Element) -> Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let rustPage, rustPage.isLive { return rustPage.layers(of: [element])[ObjectIdentifier(element)]?.isEmpty == false }
        #endif
        return element.appKitLayer != nil || element.children.contains(where: hasDrawing(in:))
    }
}

public extension LoomLayerHost {
    func attachmentLayer(id: String) -> LoomHostLayer? { element(id: id)?.appKitLayer }
}

public protocol LoomScrollMetrics: AnyObject {
    var frame: CGRect { get }
    var contentSize: CGSize { get }
    var scrollOffset: CGPoint { get }
    var contentInsetTop: CGFloat { get }
    var contentInsetBottom: CGFloat { get }
}

extension Element: LoomScrollMetrics {}

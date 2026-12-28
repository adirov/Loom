import Foundation
import LoomCore

public extension LoomView {
    func visualStyle(ofElement id: String) -> ElementStyle? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive, rustDeferredLayout { return page.style(of: id) }
        #endif
        return pageElement(id: id)?.style
    }

    func element(id: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, let field = page.inputField(id: id) {
            if rustOnly, rustDeferredLayout, !id.isEmpty, field.parent != nil { _ = page.lendRow([.string(id)]) }
            return field
        }
        if rustOnly, rustDeferredLayout, !id.isEmpty { return rustPage?.lendRow([.string(id)]) }
        if !id.isEmpty, rustPage?.excludesElement(id, built: true) == true { return nil }
        if LoomSwiftTrial.enabled { prepareInput(id: id) } else { wakeSwiftLayout(id: id) }
        #endif
        return element(id: id, within: runtime.root)
    }

    func element(id: String, within root: Element) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, root !== runtime.root, let page = rustPage, let key = page.lentIdentity(root) {
            return page.lendRow([.string(id), .int(Int(truncatingIfNeeded: key))])
        }
        #endif
        return LoomInputLookup.element(id: id, in: root)
    }

    func elements(where match: (Element) -> Bool, limit: Int = 256) -> [Element] { elements(in: nil, where: match, limit: limit) }
    func elements(in id: String?, where match: (Element) -> Bool, limit: Int = 256) -> [Element] {
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, let page = rustPage, page.isLive {
            guard limit > 0 else { return [] }
            var elements: [Element] = []
            page.inspect(false, in: id) { element, _, _ in
                if match(element) { elements.append(element) }; return elements.count < limit
            }
            return elements
        }
        wakeSwiftLayout()
        #endif
        if let id { return element(id: id).map { RenderedInspection.elements(in: $0, limit: limit, where: match) } ?? [] }
        return RenderedInspection.elements(in: runtime.root, limit: limit, where: match)
    }

    func deepestRenderedElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        wakeSwiftLayout()
        #endif
        return RenderedInspection.hit(in: runtime.root, at: point, frame: renderedFrame, isRendered: isRendered, where: match)
    }
}

protocol InspectionOutlineLayer: LoomHostLayer {
    var borderColor: LoomColor? { get set }
    var backgroundColor: LoomColor? { get set }
}

enum RenderedInspection {
    typealias Group = (elements: [Element], border: LoomColor, fill: LoomColor?)

    static func elements(in root: Element, limit: Int, where match: (Element) -> Bool) -> [Element] {
        guard limit > 0 else { return [] }
        var out: [Element] = []
        func visit(_ element: Element) -> Bool {
            guard !element.style.hidden else { return false }
            if match(element) { out.append(element); if out.count == limit { return true } }
            return element.children.contains { element.hostsChosenAlternative($0) && visit($0) }
        }
        _ = visit(root)
        return out
    }

    static func hit(in root: Element, at point: CGPoint, frame: (Element) -> CGRect, isRendered: (Element) -> Bool = \.rendered, where match: (Element) -> Bool) -> Element? {
        func visit(_ element: Element) -> Element? {
            if element.style.hidden { return nil }
            for child in element.children.reversed() { if let hit = visit(child) { return hit } }
            guard !element.kind.isTransparent, element === root || isRendered(element), match(element) else { return nil }
            return frame(element).contains(point) ? element : nil
        }
        return visit(root)
    }

    static func childBounds(_ element: Element, frame: (Element) -> CGRect) -> CGRect? {
        guard element.kind.isTransparent else { return nil }
        var drawn = CGRect.null
        for child in element.layoutChildren { let rect = frame(child); if !rect.isEmpty { drawn = drawn.union(rect) } }
        return drawn.isNull ? nil : drawn
    }

    static func frame(_ element: Element, presentation: (LoomHostLayer) -> CGRect?) -> CGRect {
        if let drawn = childBounds(element, frame: { frame($0, presentation: presentation) }) { return drawn }
        if let layer = element.renderObject as? LoomHostLayer, let rect = presentation(layer),
           rect.width.isFinite, rect.height.isFinite, rect.minX.isFinite, rect.minY.isFinite { return rect }
        let laid = LoomFocusTraversal.absoluteFrame(element)
        var parent = element.parent
        while let ancestor = parent {
            if ancestor.renderObject is LoomHostLayer {
                let moved = frame(ancestor, presentation: presentation)
                let base = LoomFocusTraversal.absoluteFrame(ancestor)
                return laid.offsetBy(dx: moved.minX - base.minX, dy: moved.minY - base.minY)
            }
            parent = ancestor.parent
        }
        return laid
    }

    static func outline<Layer: InspectionOutlineLayer>(_ groups: [Group], layers: [Layer], frame: (Element) -> CGRect, makeLayer: () -> Layer) {
        var index = 0
        for group in groups {
            for element in group.elements {
                let rect = frame(element)
                guard rect.width > 0, rect.height > 0 else { continue }
                let layer = index < layers.count ? layers[index] : makeLayer()
                layer.isHidden = false
                layer.frame = rect.integral
                layer.borderColor = group.border
                layer.backgroundColor = group.fill
                index += 1
            }
        }
        for layer in layers.dropFirst(index) { layer.isHidden = true }
    }
}

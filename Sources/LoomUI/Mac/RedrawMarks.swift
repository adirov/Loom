import AppKit
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

enum LoomRedrawMarks {
    static let shownAtStart = false
    static let fade = 0.5
    private(set) static var windows: [ObjectIdentifier: LoomWindowRedraws] = [:]
    private(set) static var drawn = Set<ObjectIdentifier>()
    private static var observer: CFRunLoopObserver?

    static func show(_ shown: Bool) {
        CALayer.exchangeDisplay()
        drawn = []
        if shown {
            look(isFirst: true)
            observer = LoomHostCommit.after(repeats: true) { look() }
        } else {
            if let observer { CFRunLoopObserverInvalidate(observer) }
            observer = nil
            LoomLayerTransaction.still { windows.values.forEach { $0.marks.removeFromSuperlayer() } }
            windows = [:]
        }
    }

    fileprivate static func note(_ layer: CALayer) {
        if Thread.isMainThread { drawn.insert(ObjectIdentifier(layer)) }
    }

    static func look(isFirst: Bool = false) {
        for window in NSApplication.shared.windows where window.isVisible {
            let redraws = windows[ObjectIdentifier(window)].flatMap { $0.window === window ? $0 : nil } ?? LoomWindowRedraws(window)
            windows[ObjectIdentifier(window)] = redraws
            redraws.look(drawn: drawn, isFirst: isFirst)
        }
        windows = windows.filter { $0.value.window != nil }
        drawn = []
    }
}

private extension CALayer {
    static func exchangeDisplay() {
        let usual = class_getInstanceMethod(CALayer.self, #selector(display)), view = class_getInstanceMethod(type(of: NSView().makeBackingLayer()), #selector(display))
        for (display, noted) in [(usual, #selector(displayNoted)), (view == usual ? nil : view, #selector(viewDisplayNoted))] {
            if let display, let noted = class_getInstanceMethod(CALayer.self, noted) { method_exchangeImplementations(display, noted) }
        }
    }

    @objc func displayNoted() {
        LoomRedrawMarks.note(self)
        displayNoted()
    }

    @objc func viewDisplayNoted() {
        LoomRedrawMarks.note(self)
        viewDisplayNoted()
    }
}

struct LayerLook: Equatable {
    let contents: AnyObject?, path: CGPath?, colors: [CGColor?], transform: CATransform3D, bounds: CGRect, position: CGPoint, contentsRect: CGRect, numbers: [CGFloat]

    init(_ layer: CALayer) {
        let shape = layer as? CAShapeLayer
        contents = layer.contents as AnyObject?
        path = shape?.path
        colors = [layer.backgroundColor, layer.borderColor, layer.shadowColor, shape?.fillColor, shape?.strokeColor] + ((layer as? CAGradientLayer)?.colors as? [CGColor] ?? [])
        (transform, bounds, position, contentsRect) = (layer.transform, layer.bounds, layer.position, layer.contentsRect)
        numbers = [layer.cornerRadius, layer.borderWidth, CGFloat(layer.opacity), CGFloat(layer.shadowOpacity), shape?.strokeStart ?? 0, shape?.strokeEnd ?? 0, shape?.lineWidth ?? 0]
    }

    var hasInk: Bool { contents != nil || path != nil || numbers[1] > 0 || colors.count > 5 || (colors[0]?.alpha ?? 0) > 0 }

    static func == (a: Self, b: Self) -> Bool {
        a.contents === b.contents && a.bounds == b.bounds && a.position == b.position && a.contentsRect == b.contentsRect && a.numbers == b.numbers
            && CATransform3DEqualToTransform(a.transform, b.transform) && a.colors == b.colors && a.path == b.path
    }
}

final class LoomWindowRedraws {
    private struct Seen {
        let layer: CALayer, look: LayerLook, place: CGRect
    }

    private(set) weak var window: NSWindow?
    let marks = LoomActionlessShape()
    private var seen: [ObjectIdentifier: Seen] = [:]

    init(_ window: NSWindow) {
        self.window = window
        (marks.zPosition, marks.opacity, marks.lineWidth) = (.greatestFiniteMagnitude, 0, 2)
    }

    func look(drawn: Set<ObjectIdentifier>, isFirst: Bool) {
        guard let content = window?.contentView, let root = content.superview?.layer ?? content.layer else { return }
        var before = seen
        var places: [CGRect] = [], kept = 0
        seen = [:]
        func visit(_ layer: CALayer, in visible: CGRect) {
            guard layer !== marks, !layer.isHidden, layer.opacity > 0 else { return }
            let id = ObjectIdentifier(layer), look = LayerLook(layer), area = layer.convert(layer.bounds, to: root)
            let place = area.intersection(visible), old = before.removeValue(forKey: id)
            seen[id] = Seen(layer: layer, look: look, place: place)
            if old != nil, look.hasInk { kept += 1 }
            if drawn.contains(id) || old.map({ $0.look != look }) ?? look.hasInk { places += [old?.place ?? .null, place] }
            let inside = layer.masksToBounds ? place : visible
            layer.sublayers?.forEach { visit($0, in: inside) }
            if let mask = layer.mask { visit(mask, in: inside) }
        }
        visit(root, in: root.bounds)
        places += before.values.filter { $0.look.hasInk }.map(\.place)
        places.removeAll { $0.isEmpty }
        guard !isFirst, !places.isEmpty else { return }
        show(places, isWhole: kept * 10 <= seen.values.filter { $0.look.hasInk }.count, on: root)
    }

    private func show(_ places: [CGRect], isWhole: Bool, on root: CALayer) {
        let color = isWhole ? LoomColor.loomRGB(0xff1744) : .loomRGB(0x00c853)
        let path = CGMutablePath()
        path.addRects(Set(isWhole ? [root.bounds] : places).map { $0.insetBy(dx: min(1, $0.width / 2), dy: min(1, $0.height / 2)) })
        LoomLayerTransaction.still {
            if marks.superlayer !== root { root.addSublayer(marks) }
            (marks.bounds, marks.anchorPoint, marks.position) = (root.bounds, .zero, root.bounds.origin)
            (marks.path, marks.strokeColor, marks.fillColor) = (path, color, color.copy(alpha: 0.12))
            let fade = CABasicAnimation(keyPath: "opacity")
            (fade.fromValue, fade.toValue, fade.duration) = (1, 0, LoomRedrawMarks.fade)
            marks.add(fade, forKey: "fade")
        }
    }
}

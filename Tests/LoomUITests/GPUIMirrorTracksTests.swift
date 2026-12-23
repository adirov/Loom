#if DEBUG && os(macOS)
import AppKit
import XCTest
@testable import LoomUI

final class GPUIMirrorTracksTests: XCTestCase {
    private let host = CALayer()
    private var renderer: CARenderer?

    override func setUpWithError() throws {
        let device = try XCTUnwrap(MTLCreateSystemDefaultDevice())
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 8, height: 8, mipmapped: false)
        descriptor.usage = [.renderTarget]
        renderer = CARenderer(mtlTexture: try XCTUnwrap(device.makeTexture(descriptor: descriptor)))
        host.speed = 0
        host.timeOffset = 100
        renderer?.layer = host
    }

    override func tearDown() { renderer?.layer = nil }

    private func basic(_ path: String, _ from: Any?, _ to: Any?, _ timing: CAMediaTimingFunctionName? = nil) -> CABasicAnimation {
        let animation = CABasicAnimation(keyPath: path)
        animation.fromValue = from
        animation.toValue = to
        animation.duration = 1
        animation.timingFunction = timing.map(CAMediaTimingFunction.init(name:))
        return animation
    }

    private func spring(_ path: String, _ from: Any?, _ to: Any?, damping: CGFloat, velocity: CGFloat = 0) -> CASpringAnimation {
        let animation = CASpringAnimation(keyPath: path)
        animation.fromValue = from
        animation.toValue = to
        animation.mass = 1
        animation.stiffness = 180
        animation.damping = damping
        animation.initialVelocity = velocity
        animation.duration = animation.settlingDuration
        return animation
    }

    private func frames(_ path: String, _ values: [Any], times: [NSNumber]? = nil) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: path)
        animation.values = values
        animation.keyTimes = times
        animation.duration = 1
        return animation
    }

    private func points(_ path: CGPath) -> [CGPoint] { points(GPUIMirrorResources.commands(path)) }

    private func points(_ commands: [GPUIPathCommand]) -> [CGPoint] {
        var last = CGPoint.zero
        return commands.flatMap { command -> [CGPoint] in
            let start = last
            switch command.verb {
            case .move:
                last = command.first
                return [last]
            case .line:
                last = command.first
                return [1, 2, 3].map { CGPoint(x: start.x + (last.x - start.x) * $0 / 3, y: start.y + (last.y - start.y) * $0 / 3) }
            case .close: return []
            default:
                last = command.third
                return [command.first, command.second, last]
            }
        }
    }

    private func rounded(_ rect: CGRect, _ radius: CGFloat) -> CGPath {
        radius == 0 ? CGPath(rect: rect, transform: nil) : CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
    }

    private func check(_ look: GPUIAnimatedLook, _ tracks: GPUILayerTracks, _ layer: CALayer, _ shown: CALayer, _ name: String, line: UInt) {
        XCTAssertEqual(look.shadowOpacity ?? Double(layer.shadowOpacity), Double(shown.shadowOpacity), accuracy: 0.002, name, line: line)
        XCTAssertTrue((tracks.picture(look) ?? layer.contents as AnyObject?) === shown.contents as AnyObject?, name, line: line)
        let color = look.background ?? layer.backgroundColor.flatMap(GPUIColor.channels) ?? .zero, expected = shown.backgroundColor.flatMap(GPUIColor.channels) ?? .zero
        for index in 0 ..< 4 { XCTAssertEqual(color[index], expected[index], accuracy: 0.002, "\(name) channel \(index)", line: line) }
        if let sides = look.shadowBox, let radii = look.shadowCorner {
            guard let box = shown.shadowPath.flatMap({ GPUIRoundedBox($0) }) else { return XCTFail("\(name) is not a box at \(time)", line: line) }
            for index in 0 ..< 4 {
                XCTAssertEqual(sides[index], box.sides[index], accuracy: 0.01, "\(name) side \(index)", line: line)
                XCTAssertEqual(radii[index], box.radii[index], accuracy: 0.01, "\(name) corner \(index)", line: line)
            }
        }
        guard let outline = tracks.outline(look) else { return }
        let found = points(outline.commands), places = (shown as? CAShapeLayer)?.path.map(points) ?? []
        XCTAssertGreaterThanOrEqual(places.count, found.count, name, line: line)
        for (point, other) in zip(found, places) {
            XCTAssertEqual(point.x, other.x, accuracy: 0.01, name, line: line)
            XCTAssertEqual(point.y, other.y, accuracy: 0.01, name, line: line)
        }
    }

    private func check(_ name: String, isSupported: Bool = true, transform: CATransform3D = CATransform3DIdentity, on layer: CALayer = CALayer(), _ animations: [CAAnimation], line: UInt = #line) throws {
        layer.delegate = LoomActionlessDelegate.shared
        layer.frame = CGRect(x: 10, y: 20, width: 60, height: 40)
        layer.cornerRadius = 4
        layer.opacity = 0.8
        layer.transform = transform
        host.timeOffset = 100
        host.addSublayer(layer)
        for (index, animation) in animations.enumerated() {
            if animation.beginTime == 0 { animation.beginTime = 100 }
            layer.add(animation, forKey: "\(index)")
        }
        CATransaction.flush()
        let own = GPUILayerGeometry(layer, isTransformLayer: false)
        let made = GPUILayerTracks(layer, model: own)
        XCTAssertEqual(made != nil, isSupported, name, line: line)
        guard let tracks = made else { return }
        for step in 0 ..< 24 {
            let time = 100 + Double(step) * 0.0913
            host.timeOffset = time
            CATransaction.flush()
            var sample = GPUIAnimated(own, opacity: layer.opacity, cornerRadius: layer.cornerRadius)
            let now = layer.convertTime(CACurrentMediaTime(), from: nil)
            var look = GPUIAnimatedLook()
            guard !(layer.animationKeys() ?? []).isEmpty, tracks.apply(at: now, to: &sample), tracks.apply(at: now, to: &look) else { break }
            let shown = try XCTUnwrap(layer.presentation())
            if tracks.changesLook { check(look, tracks, layer, shown, name, line: line) }
            let transform = sample.transform
            let pairs: [(String, CGFloat, CGFloat)] = [
                ("x", sample.position.x, shown.position.x), ("y", sample.position.y, shown.position.y),
                ("left", sample.bounds.minX, shown.bounds.minX), ("top", sample.bounds.minY, shown.bounds.minY),
                ("width", sample.bounds.width, shown.bounds.width), ("height", sample.bounds.height, shown.bounds.height),
                ("opacity", CGFloat(sample.opacity), CGFloat(shown.opacity)), ("radius", CGFloat(sample.cornerRadius), shown.cornerRadius),
                ("m11", transform.m11, shown.transform.m11), ("m12", transform.m12, shown.transform.m12),
                ("m21", transform.m21, shown.transform.m21), ("m22", transform.m22, shown.transform.m22),
                ("m41", transform.m41, shown.transform.m41), ("m42", transform.m42, shown.transform.m42),
            ]
            for (part, value, expected) in pairs {
                XCTAssertEqual(value, expected, accuracy: 0.002, "\(name) \(part) at \(time - 100)", line: line)
            }
        }
        layer.removeFromSuperlayer()
    }

    func testTracksMatchCoreAnimation() throws {
        let from = NSValue(point: CGPoint(x: 5, y: 90)), to = NSValue(point: CGPoint(x: 70, y: 10))
        let small = NSValue(caTransform3D: CATransform3DMakeScale(0.4, 0.6, 1)), whole = NSValue(caTransform3D: CATransform3DIdentity)
        for timing in [nil, CAMediaTimingFunctionName.easeIn, .easeOut, .easeInEaseOut, .default] {
            try check("opacity", [basic("opacity", 0, 1, timing)])
            try check("position", [basic("position", from, to, timing)])
        }
        try check("model ends", [basic("position", from, nil, .easeOut)])
        try check("model starts", [basic("transform.rotation.z", nil, 6.28)])
        try check("sides", [basic("position.x", 5, 50), basic("bounds.size.width", 5, 90), basic("cornerRadius", 0, 12)])
        try check("bounds", [basic("bounds", NSValue(rect: CGRect(x: 1, y: 2, width: 3, height: 4)), NSValue(rect: CGRect(x: 9, y: 8, width: 70, height: 60)))])
        try check("scale", [basic("transform.scale", 0.3, 1), basic("transform.translation.y", 12, 0), basic("transform.translation.x", -7, 3)])
        try check("matrix", [basic("transform", small, whole, .easeInEaseOut)])
        let placed = CATransform3DTranslate(CATransform3DMakeScale(0.5, 0.7, 1), 6, 9, 0)
        try check("matrix on a scaled layer", transform: placed, [basic("transform", small, whole), basic("opacity", 0, 1)])
        try check("matrix to the model", transform: placed, [basic("transform", small, nil)])
        try check("faded scaled layer", transform: placed, [basic("opacity", 0, 1)])
        try check("blur", [basic("filters.gaussianBlur.inputRadius", 0, 8), basic("opacity", 0, 1)])
        try check("bouncy", [spring("position", from, to, damping: 10), spring("transform", small, whole, damping: 14)])
        try check("critical", [spring("transform.scale", 0.2, 1, damping: 2 * CGFloat(180).squareRoot())])
        let fast = spring("position.y", 4, 40, damping: 18, velocity: 6)
        fast.timingFunction = CAMediaTimingFunction(name: .linear)
        try check("fast", [fast])
        try check("keys", [frames("opacity", [0, 1, 0.3, 0.8]), frames("transform.scale", [1, 0.5, 1.4], times: [0, 0.2, 1])])
        try check("pop", [frames("transform.scale", [1, 1.5, 0.9, 1]), frames("transform.rotation", [0, -0.24, 0.17, 0])])
        try check("pop turned first", [frames("transform.rotation.z", [0, 2.9, -2.8]), frames("transform.scale", [0.2, 1.5, 1])])
        let steps = frames("position", [from, to, from])
        steps.calculationMode = .discrete
        try check("steps", [steps])
        let eased = frames("position.x", [0, 50, 20])
        eased.timingFunctions = [CAMediaTimingFunction(name: .easeIn), CAMediaTimingFunction(name: .easeOut)]
        try check("eased keys", [eased])
        let added = basic("position", from, NSValue(point: .zero), .easeOut)
        added.isAdditive = true
        let also = basic("position.y", 30, 0)
        also.isAdditive = true
        try check("additive", [added, also])
        let late = basic("opacity", 0, 1)
        late.beginTime = 100.4
        try check("late", [late])
        let held = basic("opacity", 0, 1)
        held.beginTime = 100.4
        held.fillMode = .both
        held.isRemovedOnCompletion = false
        try check("held", [held])
        let turned = basic("position.x", 0, 40)
        turned.autoreverses = true
        turned.repeatCount = 3
        turned.duration = 0.3
        turned.speed = 1.3
        turned.timeOffset = 0.1
        try check("repeats", [turned])
        let group = CAAnimationGroup()
        let second = basic("transform.scale", 0.5, 1, .easeOut)
        second.beginTime = 0.3
        second.duration = 0.4
        second.fillMode = .both
        group.animations = [basic("opacity", 0, 1), second]
        group.duration = 1
        try check("group", [group])
    }

    private func picture() throws -> CGImage {
        let context = CGContext(data: nil, width: 2, height: 2, bitsPerComponent: 8, bytesPerRow: 8, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)
        return try XCTUnwrap(context?.makeImage())
    }

    private func card() -> CALayer {
        let layer = CALayer()
        layer.backgroundColor = CGColor(srgbRed: 0.2, green: 0.4, blue: 0.6, alpha: 0.5)
        layer.shadowOpacity = 0.3
        layer.shadowPath = rounded(CGRect(x: 0, y: 0, width: 60, height: 40), 8)
        return layer
    }

    private func bubble(_ rect: CGRect, _ topLeading: CGFloat, _ topTrailing: CGFloat, _ bottomTrailing: CGFloat, _ bottomLeading: CGFloat) -> CGPath {
        var corners = LoomCornerRadii()
        (corners.topLeading, corners.topTrailing, corners.bottomTrailing, corners.bottomLeading) = (topLeading, topTrailing, bottomTrailing, bottomLeading)
        return corners.path(rect)
    }

    private func blob(_ size: CGFloat) -> CGPath {
        let path = CGMutablePath()
        path.move(to: CGPoint(x: size, y: 0))
        path.addCurve(to: CGPoint(x: 0, y: size), control1: CGPoint(x: size * 1.2, y: size), control2: CGPoint(x: size, y: size * 1.4))
        path.addLine(to: CGPoint(x: -size, y: 0))
        path.closeSubpath()
        return path
    }

    func testAnimatedLooksMatchCoreAnimation() throws {
        let red = CGColor(srgbRed: 1, green: 0, blue: 0.2, alpha: 1), gray = CGColor(gray: 0.5, alpha: 0.25), wide = CGColor(colorSpace: try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3)), components: [0, 1, 0, 1])
        for timing in [nil, CAMediaTimingFunctionName.easeIn, .easeInEaseOut] {
            try check("color", on: card(), [basic("backgroundColor", red, gray, timing)])
            try check("shadow", on: card(), [basic("shadowOpacity", 0, 0.9, timing)])
        }
        try check("wide color", on: card(), [basic("backgroundColor", wide, nil)])
        try check("color to the model", on: card(), [basic("backgroundColor", red, nil), basic("opacity", 0, 1)])
        try check("color keys", on: card(), [frames("backgroundColor", [red, gray, wide])])
        let path = rounded(CGRect(x: -4, y: 2, width: 120, height: 30), 15), square = rounded(CGRect(x: 0, y: 0, width: 10, height: 20), 0)
        try check("shadow path", on: card(), [spring("shadowPath", path, nil, damping: 14), spring("shadowOpacity", 0, nil, damping: 40)])
        let plain = card()
        plain.shadowPath = square
        try check("square shadow", on: plain, [basic("shadowPath", rounded(CGRect(x: 5, y: 5, width: 40, height: 10), 0), nil, .easeOut)])
        let small = bubble(CGRect(x: 0, y: 0, width: 60, height: 40), 18, 18, 4, 18), tall = bubble(CGRect(x: -20, y: 4, width: 200, height: 90), 18, 6, 18, 30)
        for timing in [nil, CAMediaTimingFunctionName.easeInEaseOut] { try check("bubble shadow", on: card(), [basic("shadowPath", small, tall, timing)]) }
        let bubbled = card()
        bubbled.shadowPath = small
        try check("bubble shadow to the model", on: bubbled, [spring("shadowPath", tall, nil, damping: 26)])
        try check("bubble shadow keys", on: card(), [frames("shadowPath", [small, tall, bubble(CGRect(x: 0, y: 0, width: 40, height: 40), 20, 20, 20, 20)])])
        let first = try picture(), second = try picture(), third = try picture()
        for (from, to) in [(first, second), (first, nil), (nil, second)] as [(CGImage?, CGImage?)] {
            let layer = card()
            layer.contents = third
            try check("picture", on: layer, [basic("contents", from, to, .easeIn), basic("bounds.size.width", 5, 90)])
        }
        try check("picture keys", on: card(), [frames("contents", [first, second, third])])
        let slides = frames("contents", [first, second, third])
        slides.calculationMode = .discrete
        try check("slides", on: card(), [slides])
        let shape = CAShapeLayer()
        shape.path = blob(20)
        try check("outline", on: shape, [basic("path", blob(5), nil, .easeInEaseOut)])
        try check("outline keys", on: shape, [frames("path", [blob(5), blob(40), blob(12), blob(30)]), frames("transform.scale", [1, 1.4, 1])])
        let group = CAAnimationGroup()
        group.animations = [basic("backgroundColor", red, gray), basic("shadowOpacity", 0, 1)]
        group.duration = 1
        try check("group", on: card(), [group])
        try check("transition", [CATransition(), basic("bounds.size.width", 5, 90)])
        for path in ["contents", "backgroundColor", "position", "shadowRadius"] {
            let layer = card()
            layer.contents = first
            try check("\(path) without ends", on: layer, [basic(path, nil, nil), basic("bounds.size.width", 5, 90)])
        }
    }

    func testTurnedMatricesMatchCoreAnimation() throws {
        func turned(_ angle: CGFloat, _ x: CGFloat = 1, _ y: CGFloat = 1, _ move: CGFloat = 0) -> CATransform3D {
            CATransform3DConcat(CATransform3DConcat(CATransform3DMakeScale(x, y, 1), CATransform3DMakeRotation(angle, 0, 0, 1)), CATransform3DMakeTranslation(move, move, 0))
        }
        func value(_ transform: CATransform3D) -> NSValue { NSValue(caTransform3D: transform) }
        try check("turn", [basic("transform", value(turned(1)), value(turned(0)))])
        try check("quarter turn", [basic("transform", value(turned(-.pi / 2)), nil, .easeOut)])
        let flipped = CATransform3DMakeScale(-1, -1, 1)
        for half in [turned(.pi), turned(-.pi), flipped] {
            try check("half a turn", [basic("transform", value(half), nil)])
            try check("half a turn back", transform: half, [basic("transform", value(turned(0)), nil)])
        }
        try check("across", [basic("transform", value(turned(-.pi / 2)), value(turned(.pi / 2)))])
        try check("flipped keys", [frames("transform", [turned(0), flipped, turned(0.5), flipped].map(value))])
        try check("shorter way", [basic("transform", value(turned(3)), value(turned(-3)))])
        try check("turned and stretched", [spring("transform", value(turned(1, 0.5, 2, 10)), value(turned(-0.4)), damping: 12)])
        try check("turned keys", [frames("transform", [turned(1), turned(2.5, 2, 2), turned(-2.5), turned(0)].map(value))])
        try check("turned model", transform: turned(0.7, 1.5, 0.5, 6), [basic("transform", value(turned(0, 0.5)), nil), basic("opacity", 0, 1)])
        let placed = CATransform3DTranslate(CATransform3DMakeScale(2, 2, 1), 5, 5, 0)
        try check("scale on a scaled layer", transform: placed, [basic("transform.scale", 0.5, 1), frames("transform.translation.x", [0, 9, 4])])
        try check("overdamped", [spring("opacity", 0, 1, damping: 90), spring("position.x", 0, 80, damping: 40, velocity: 5)])
    }

    func testUnusualAnimationsAreLeftToCoreAnimation() throws {
        let small = NSValue(caTransform3D: CATransform3DMakeScale(0.4, 0.6, 1)), whole = NSValue(caTransform3D: CATransform3DIdentity)
        var almost = CATransform3DMakeScale(-1, -1, 1)
        (almost.m12, almost.m21) = (1e-9, -1e-9)
        try check("almost half a turn", isSupported: false, [basic("transform", NSValue(caTransform3D: almost), whole)])
        let bent = spring("opacity", 0, 1, damping: 12)
        bent.timingFunction = CAMediaTimingFunction(name: .easeIn)
        try check("bent spring", isSupported: false, [bent])
        try check("turned in depth", isSupported: false, [basic("transform", NSValue(caTransform3D: CATransform3DMakeRotation(1, 0, 1, 0)), whole)])
        let color = basic("backgroundColor", CGColor(gray: 0, alpha: 0.1), CGColor(gray: 1, alpha: 0.1))
        color.isAdditive = true
        try check("added color", isSupported: false, on: card(), [color])
        try check("two colors", isSupported: false, on: card(), [basic("backgroundColor", CGColor.black, CGColor.white), basic("backgroundColor", CGColor.white, CGColor.black)])
        try check("shadow without a path", isSupported: false, [basic("shadowPath", CGPath(rect: .zero, transform: nil), CGPath(rect: CGRect(x: 0, y: 0, width: 9, height: 9), transform: nil))])
        try check("shadow of another shape", isSupported: false, on: card(), [basic("shadowPath", rounded(CGRect(x: 0, y: 0, width: 9, height: 9), 0), nil)])
        try check("free shadow", isSupported: false, on: card(), [basic("shadowPath", blob(9), nil)])
        let sharp = bubble(CGRect(x: 0, y: 0, width: 60, height: 40), 18, 18, 0, 18), round = bubble(CGRect(x: 0, y: 0, width: 60, height: 40), 18, 18, 4, 18)
        try check("shadow that loses a corner", isSupported: false, on: card(), [basic("shadowPath", sharp, round)])
        let shape = CAShapeLayer()
        shape.path = blob(20)
        try check("another outline", isSupported: false, on: shape, [basic("path", rounded(CGRect(x: 0, y: 0, width: 9, height: 9), 2), nil)])
        let path = CAKeyframeAnimation(keyPath: "position")
        path.path = CGPath(rect: CGRect(x: 0, y: 0, width: 30, height: 30), transform: nil)
        path.duration = 1
        try check("path", isSupported: false, [path])
        try check("stretched turn", isSupported: false, [basic("transform.scale.x", 0.5, 1), basic("transform.rotation", 0, 1)])
        try check("open scale on a scaled layer", isSupported: false, transform: small.caTransform3DValue, [basic("transform.scale", 0.5, nil)])
    }
}
#endif

import Foundation
import LoomCore
import LoomGeometry

extension LoomPictureDrawing {
    @discardableResult
    func draw(in context: CGContext) -> Bool {
        var masks: [Mask] = []
        for step in steps {
            if step.masks != masks {
                let kept = zip(masks, step.masks).prefix { $0 == $1 }.count
                for _ in kept ..< masks.count { context.restoreGState() }
                for mask in step.masks[kept...] {
                    context.saveGState()
                    mask.clip(context)
                }
                masks = step.masks
            }
            step.draw(in: context)
        }
        for _ in masks { context.restoreGState() }
        return true
    }
}

private extension LoomPictureDrawing.Blend {
    var native: CGBlendMode {
        switch self {
        case .normal: return .normal
        case .copy: return .copy
        case .softLight: return .softLight
        case .sourceIn: return .sourceIn
        case .destinationIn: return .destinationIn
        case .destinationOut: return .destinationOut
        case .difference: return .difference
        }
    }
}

private extension LoomPictureDrawing.Mask {
    func clip(_ context: CGContext) {
        context.concatenate(transform)
        switch shape {
        case let .image(image, quality):
            context.interpolationQuality = quality.native
            context.clip(to: rect, mask: image)
        case let .roundedRect(radius):
            context.addPath(LoomImageOptions(radius: radius).cornerPath(in: rect))
            context.clip()
        case let .path(data, box):
            var upright = CGAffineTransform(a: rect.width / box.width, b: 0, c: 0, d: -(rect.height / box.height), tx: rect.minX, ty: rect.minY + rect.height)
            guard box.width > 0, box.height > 0, let path = LoomPathData.path(data)?.copy(using: &upright) else { break }
            context.addPath(path)
            context.clip()
        }
        context.concatenate(transform.inverted())
    }
}

private extension LoomPictureDrawing.Step {
    func draw(in context: CGContext) {
        let nested = !transform.isIdentity || blend == .destinationIn
        if nested {
            context.saveGState()
            context.concatenate(transform)
        }
        context.setBlendMode(blend.native)
        context.setAlpha(opacity)
        switch content {
        case let .clear(rect):
            context.clear(rect)
        case let .fill(color, rect):
            context.setFillColor(color ?? CGColor(gray: 0, alpha: 1))
            context.fill(rect)
        case let .ellipse(color, rect):
            context.setFillColor(color ?? CGColor(gray: 0, alpha: 1))
            context.fillEllipse(in: rect)
        case let .ellipseStroke(color, rect, width):
            context.setStrokeColor(color ?? CGColor(gray: 0, alpha: 1))
            context.setLineWidth(width)
            context.strokeEllipse(in: rect)
        case let .image(image, rect, quality):
            if blend == .destinationIn { context.clip(to: rect) }
            context.interpolationQuality = quality.native
            context.draw(image, in: rect)
        case let .line(label, rect):
            let line = label.line, ink = line.inkBounds
            context.textPosition = LoomTextMeasure.centeredPen(for: ink, in: rect, scale: context.scale)
            line.draw(in: context)
        case let .gradient(colors, locations, start, end):
            let space = context.colorSpace.flatMap { $0 == deviceColorSpace ? $0 : nil } ?? CGColorSpaceCreateDeviceRGB()
            guard let gradient = CGGradient(colorsSpace: space, colors: colors as CFArray, locations: locations) else { break }
            context.drawLinearGradient(gradient, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        }
        if nested { context.restoreGState() }
    }
}

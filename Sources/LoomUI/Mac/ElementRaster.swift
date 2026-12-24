import LoomCore
import LoomGeometry

extension LoomView {
    public func renderedImage(of rect: CGRect, scale: CGFloat) -> CGImage? {
        guard let root = layer else { return nil }
        return LoomRaster.image(in: rect, scale: scale, flipped: isFlipped) { root.render(in: $0) }
    }

    public func renderedImage(ofElement id: String, scale: CGFloat) -> (image: CGImage, frame: CGRect)? {
        guard let element = element(id: id) else { return nil }
        let frame = rect(of: element)
        guard let image = renderedImage(of: frame, scale: scale) else { return nil }
        return (image, frame)
    }
}

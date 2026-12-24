import Foundation
import LoomCore

protocol LoomRasterBackend {
    associatedtype Context
    associatedtype Image

    func makeContext(width: Int, height: Int) -> Context?
    func scale(_ context: Context, x: CGFloat, y: CGFloat)
    func translate(_ context: Context, x: CGFloat, y: CGFloat)
    func finish(_ context: Context) -> Image?
}

extension LoomRasterBackend {
    func capture(size: CGSize, scale: CGFloat, flipped: Bool, pixelLimit: Int, render: (Context) -> Void) -> Image? {
        guard let pixels = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale),
              let rect = LoomRasterPolicy.captureRect(pixelWidth: pixels.width, pixelHeight: pixels.height, limit: pixelLimit) else { return nil }
        return image(in: rect, scale: 1, flipped: flipped) { context in
            self.scale(context, x: scale, y: scale)
            render(context)
        }
    }

    func image(in rect: CGRect, scale: CGFloat, flipped: Bool, draw: (Context) -> Void) -> Image? {
        guard let plan = LoomRasterPlan(rect, scale: scale, flipped: flipped),
              let context = makeContext(width: plan.width, height: plan.height) else { return nil }
        plan.place(scaleBy: { self.scale(context, x: $0, y: $1) },
                   translateBy: { translate(context, x: $0, y: $1) })
        draw(context)
        return finish(context)
    }
}

private struct LoomContextRaster: LoomRasterBackend {
    let space: LoomColorSpace

    func makeContext(width: Int, height: Int) -> LoomDrawingContext? { LoomRasterSpace.context(width: width, height: height, space: space) }
    func scale(_ context: LoomDrawingContext, x: CGFloat, y: CGFloat) { context.scaleBy(x: x, y: y) }
    func translate(_ context: LoomDrawingContext, x: CGFloat, y: CGFloat) { context.translateBy(x: x, y: y) }
    func finish(_ context: LoomDrawingContext) -> LoomPixelImage? { context.makeImage() }
}

public enum LoomRaster {
    static func capture(size: CGSize, scale: CGFloat, flipped: Bool, pixelLimit: Int = LoomRuntimeLimits.bitmapPixels, render: (LoomDrawingContext) -> Void) -> LoomPixelImage? {
        LoomContextRaster(space: LoomRasterSpace.sRGB).capture(size: size, scale: scale, flipped: flipped, pixelLimit: pixelLimit, render: render)
    }

    public static func image(in rect: CGRect, scale: CGFloat, flipped: Bool = true, space: LoomColorSpace = LoomRasterSpace.device, draw: (LoomDrawingContext) -> Void) -> LoomPixelImage? {
        LoomContextRaster(space: space).image(in: rect, scale: scale, flipped: flipped, draw: draw)
    }
}

public extension LoomCoreTextBackend.Label {
    func picture(size: CGSize, at origin: CGPoint, scale: CGFloat) -> LoomPixelImage? {
        LoomRaster.text(size: size, scale: scale, flipped: false) { draw(at: origin) }
    }
}

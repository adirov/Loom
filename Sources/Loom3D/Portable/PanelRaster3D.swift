import Foundation
import LoomSIMD

public final class PanelPicture3D {
    let rasterAsset = RasterAsset3D()
    private static let maxSide = 1 << 22

    public let width: Int, height: Int
    let texels: [SIMD4<UInt8>]
    let extent: SIMD2<Float>

    public init?(width: Int, height: Int, extent: CGSize, texels: [SIMD4<UInt8>]) {
        guard width > 0, height > 0, max(width, height) <= Self.maxSide, texels.count == width * height else { return nil }
        (self.width, self.height, self.texels) = (width, height, texels)
        self.extent = SIMD2(Float(extent.width), Float(extent.height))
    }
}

struct PanelQuad3D {
    let node: Node3D, world: M4
    let bevel: Float, picture: PanelPicture3D

    var isLit: Bool { node.material != RasterSurface3D.unlit }
}

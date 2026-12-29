import Foundation

struct LoomTabInk<Layer> {
    var icons: [Layer]
    var neutral: CGColor
    var selected: CGColor
}

final class LoomTabIconInk<Layer: TabInkLayer> where Layer.Related == Layer {
    var ink: LoomTabInk<Layer>?
    let masks = MetalTabInkMasks()

    init() where Layer == CALayer {}
}

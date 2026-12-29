import CLoomBridge
import Foundation
import LoomCore
import LoomSIMD

struct TiltShift3D: Equatable {
    var focus: Float
    var band: Float
    var blur: Float

    private var parameters: LoomTiltFocus { LoomTiltFocus(center: focus, band: band, blur: blur) }

    init(focus: Float, band: Float, blur: Float) {
        let value = loom_tilt_focus(focus, band, blur)
        self.focus = value.center
        self.band = value.band
        self.blur = value.blur
    }

    init?(_ value: Value?) {
        guard let list = value?.asList, list.count == 3 else { return nil }
        self.init(focus: Scene3DModel.float(list[0], 0.5), band: Scene3DModel.float(list[1], 0.1), blur: Scene3DModel.float(list[2], 0))
        guard blur > 0, focus - band > 0 || focus + band < 1 else { return nil }
    }

    func ramp(atY y: Float) -> Float { loom_tilt_ramp(parameters, y) }
    func sigma(atY y: Float, pixelsPerPoint: Float) -> Float { blur * pixelsPerPoint * ramp(atY: y) }
    static func level(forSigma sigma: Float) -> Float { loom_tilt_level(sigma) }

    static func levelCount(sigma: Float, width: Int, height: Int) -> Int {
        loom_tilt_count(sigma, width, height)
    }

    func blurredRows(height: Int) -> [Range<Int>] {
        guard height > 0 else { return [] }
        let rows = loom_tilt_rows(parameters, height)
        if rows.top == height { return [0..<height] }
        return [0..<rows.top, rows.bottom..<height].filter { !$0.isEmpty }
    }
}

struct TiltShiftFrame {
    var effect: TiltShift3D
    var pixelsPerPoint: Float
}

import LoomCore

extension LoomHSV {
    public init?(hex: String) {
        guard let packed = LoomHSV.packed(hex) else { return nil }
        self.init(native: packed)
    }

    fileprivate init(native packed: UInt32) {
        let color = LoomColorPickerPalette.components(packed)
        self.init(hue: color.hue, saturation: color.saturation, brightness: color.brightness)
    }

    public var cgColor: CGColor {
        let c = rgb
        return CGColor.loomSRGB(red: c.red, green: c.green, blue: c.blue, alpha: 1)
    }
}

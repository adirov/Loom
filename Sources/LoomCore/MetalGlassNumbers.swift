enum MetalGlassNumber: Int, CaseIterable {
    case
        aberrationAmount, aberrationAngle, aberrationHeight, aberrationOffset, bleedAmount, bleedBlurRadius, bleedColorMatrixBlack,
        bleedColorMatrixSaturation, bleedColorMatrixWhite, bleedDarkenBlend, bleedDistance0, bleedDistance1, bleedHeight, bleedOpacity,
        blurDistance0, blurDistance1, blurDistance2, blurDistance3, blurFillBlurRadius, blurFillDarkenOpacity, blurFillLightenOpacity,
        blurFillNormalOpacity, blurOpacity0, blurOpacity1, blurOpacity2, blurOpacity3, blurRadius, clamp, clampPreserveHue,
        faceColorMatrixBlack, faceColorMatrixMaxLuma, faceColorMatrixMaxLumaSDR, faceColorMatrixSaturation, faceColorMatrixWhite,
        faceOpacity, innerRefractionAmount, innerRefractionHeight, keyFillHighlightAmount, keyFillHighlightAngle, keyFillHighlightColorBias,
        keyFillHighlightEffectOffset, keyFillHighlightHeight, keyFillHighlightSpread, keyFillHighlightSpreadSDR, maxHeadroom,
        outerRefractionAmount, outerRefractionHeight, refractionDistance0, refractionDistance1, refractionOpacity, ringShadowBlurRadius,
        ringShadowMask, ringShadowOffset, ringShadowOpacity, ringShadowStrokeWidth, sdrGradientDistance0, sdrGradientDistance1,
        sdrHoldingToneEnabled, sdrHoldingToneWhite, sdrShadowOpacity, shadowAmount, shadowBlurRadius, shadowColorMatrixBlack,
        shadowColorMatrixSaturation, shadowColorMatrixWhite, shadowDistanceOffset, shadowHeight, shadowOpacity, shadowRadius,
        shadowVibrancyContribution, backdropClarity

    static let names = [
        "AberrationAmount", "AberrationAngle", "AberrationHeight", "AberrationOffset", "BleedAmount", "BleedBlurRadius",
        "BleedColorMatrixBlack", "BleedColorMatrixSaturation", "BleedColorMatrixWhite", "BleedDarkenBlend", "BleedDistance0",
        "BleedDistance1", "BleedHeight", "BleedOpacity", "BlurDistance0", "BlurDistance1", "BlurDistance2", "BlurDistance3",
        "BlurFillBlurRadius", "BlurFillDarkenOpacity", "BlurFillLightenOpacity", "BlurFillNormalOpacity", "BlurOpacity0", "BlurOpacity1",
        "BlurOpacity2", "BlurOpacity3", "BlurRadius", "Clamp", "ClampPreserveHue", "FaceColorMatrixBlack", "FaceColorMatrixMaxLuma",
        "FaceColorMatrixMaxLumaSDR", "FaceColorMatrixSaturation", "FaceColorMatrixWhite", "FaceOpacity", "InnerRefractionAmount",
        "InnerRefractionHeight", "KeyFillHighlightAmount", "KeyFillHighlightAngle", "KeyFillHighlightColorBias",
        "KeyFillHighlightEffectOffset", "KeyFillHighlightHeight", "KeyFillHighlightSpread", "KeyFillHighlightSpreadSDR", "MaxHeadroom",
        "OuterRefractionAmount", "OuterRefractionHeight", "RefractionDistance0", "RefractionDistance1", "RefractionOpacity",
        "RingShadowBlurRadius", "RingShadowMask", "RingShadowOffset", "RingShadowOpacity", "RingShadowStrokeWidth", "SDRGradientDistance0",
        "SDRGradientDistance1", "SDRHoldingToneEnabled", "SDRHoldingToneWhite", "SDRShadowOpacity", "ShadowAmount", "ShadowBlurRadius",
        "ShadowColorMatrixBlack", "ShadowColorMatrixSaturation", "ShadowColorMatrixWhite", "ShadowDistanceOffset", "ShadowHeight",
        "ShadowOpacity", "ShadowRadius", "ShadowVibrancyContribution", "BackdropClarity",
    ]

    private static let places = Dictionary(uniqueKeysWithValues: zip(names, allCases))

    init?(name: String) {
        guard let place = Self.places[name] else { return nil }
        self = place
    }
}

public struct MetalGlassNumbers: Hashable, ExpressibleByDictionaryLiteral {
    private(set) var values: [Double]
    private(set) var low: UInt64 = 0
    private(set) var high: UInt64 = 0

    public init(dictionaryLiteral elements: (String, Double)...) {
        values = [Double](repeating: 0, count: MetalGlassNumber.names.count)
        for (name, value) in elements { self[name] = value }
    }

    init(recipe: [Double]) {
        let count = MetalGlassNumber.names.count
        values = recipe
        low = recipe[count].bitPattern
        high = recipe[count + 1].bitPattern
    }

    private var payload: ArraySlice<Double> { values.prefix(MetalGlassNumber.names.count) }
    public static func == (a: Self, b: Self) -> Bool { a.low == b.low && a.high == b.high && a.payload == b.payload }
    public func hash(into hasher: inout Hasher) { hasher.combine(low); hasher.combine(high); hasher.combine(payload) }

    public subscript(name: String) -> Double? {
        get { MetalGlassNumber(name: name).flatMap { self[$0] } }
        set { if let number = MetalGlassNumber(name: name) { self[number] = newValue } }
    }

    subscript(number: MetalGlassNumber) -> Double? {
        get {
            let i = number.rawValue
            return (i < 64 ? low : high) & (1 &<< i) == 0 ? nil : values[i]
        }
        set {
            let i = number.rawValue, bit = UInt64(1) &<< number.rawValue
            if i < 64 { low = newValue == nil ? low & ~bit : low | bit }
            else { high = newValue == nil ? high & ~bit : high | bit }
            values[i] = newValue ?? 0
        }
    }
}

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
    private var values = [Double?](repeating: nil, count: MetalGlassNumber.allCases.count)

    public init(dictionaryLiteral elements: (String, Double)...) {
        for (name, value) in elements { self[name] = value }
    }

    public subscript(name: String) -> Double? {
        get { MetalGlassNumber(name: name).flatMap { values[$0.rawValue] } }
        set { if let number = MetalGlassNumber(name: name) { values[number.rawValue] = newValue } }
    }

    subscript(number: MetalGlassNumber) -> Double? {
        get { values[number.rawValue] }
        set { values[number.rawValue] = newValue }
    }
}

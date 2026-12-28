import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextBaselineTests: LoomUITestCase {
    private func family(_ regular: String, _ bold: String) -> LoomFontFamily? {
        guard NSFont(name: regular, size: 12) != nil, NSFont(name: bold, size: 12) != nil else { return nil }
        return LoomFontFamily(id: regular, font: { size, weight, _ in
            NSFont(name: weight.rawValue >= NSFont.Weight.semibold.rawValue ? bold : regular, size: size) ?? .systemFont(ofSize: size)
        })
    }

    private func capCentre(text: String, size: Int, weight: String, box: Int, counter: Bool, family: LoomFontFamily?) throws -> (centre: CGFloat, inLine: CGFloat, height: CGFloat, font: NSFont) {
        let source = "VStack(alignment: .leading) { HStack(spacing: 0) { Text(\"\(text)\").font(size: \(size), weight: .\(weight)).lineLimit(1).padding(h: 5)\(counter ? ".counter()" : "").id(\"label\") }.justify(.center).pixelCenter(\"round\").frame(minWidth: \(box), height: \(box)).id(\"pill\") }"
        let view = try loomView(source, width: 300, height: 200, encoded: true)
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 200), deferred: true)
        if let family {
            var theme = view.theme
            theme.fontFamily = family
            view.theme = theme
        }
        view.updateNow()
        let e = try XCTUnwrap(view.element(id: "label")), container = try XCTUnwrap(view.element(id: "pill"))
        let layer = try XCTUnwrap(view.attachmentLayers(id: "label").flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.contents != nil })
        let origin = try XCTUnwrap(layer.superlayer).convert(layer.frame, to: view.layer).minY - view.rect(of: e).minY
        let baseline: CGFloat
        let font: NSFont
        if counter {
            let box = view.textSystem.counterBox(e)
            baseline = origin + box.baseline
            font = view.textSystem.theme.font(box.key.font)
        } else {
            let box = try XCTUnwrap(view.textBox(e))
            baseline = origin + box.origins[0].y
            font = view.textSystem.theme.font(box.key.font)
        }
        XCTAssertEqual(container.frame.height, CGFloat(box))
        return (e.frame.minY + baseline - font.capHeight / 2, baseline - font.capHeight / 2 - e.frame.height / 2, e.frame.height, font)
    }

    func testSkinFontsSitInFixedHeightBoxesWhereTheSystemFontSits() throws {
        let families = [family("AvenirNext-Regular", "AvenirNext-Bold"), family("Verdana", "Verdana-Bold"), family("GillSans", "GillSans-Bold"), family("Georgia", "Georgia-Bold")].compactMap { $0 }
        XCTAssertGreaterThanOrEqual(families.count, 2, "macOS ships these families")
        for family in families {
            for size in [10, 11, 12, 13, 14, 15, 17] {
                for box in [19, 20, 22, 30] {
                    for counter in [false, true] {
                        let label = "\(family.id) \(size) in \(box)\(counter ? " counter" : "")"
                        let system = try capCentre(text: "250", size: size, weight: "bold", box: box, counter: counter, family: nil)
                        let skin = try capCentre(text: "250", size: size, weight: "bold", box: box, counter: counter, family: family)
                        XCTAssertTrue(skin.font.fontName.hasPrefix(family.id.prefix(4)), label)
                        XCTAssertEqual(skin.inLine, system.inLine, accuracy: 0.5, "\(label) in its line")
                        let parity: CGFloat = Int(skin.height - system.height) % 2 == 0 ? 0 : 0.5
                        if CGFloat(box) >= skin.height {
                            XCTAssertEqual(skin.centre, system.centre, accuracy: 0.5 + parity, label)
                        }
                    }
                }
            }
        }
    }

    func testSystemAndMonospacedFontsKeepTheirPlacement() {
        for size: CGFloat in [9, 10, 11, 12, 13, 15, 17, 20, 24] {
            for font in [NSFont.systemFont(ofSize: size), NSFont.systemFont(ofSize: size, weight: .bold), NSFont.monospacedDigitSystemFont(ofSize: size, weight: .regular), NSFont(name: "Menlo-Regular", size: size)].compactMap({ $0 }) {
                let height = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
                XCTAssertEqual(LoomTextBaseline.lift(font, lineHeight: height, spacing: floor(height * 0.12)), 0, font.fontName)
                XCTAssertEqual(LoomTextBaseline.first(font), height - floor(height * 0.12) * 2, font.fontName)
            }
        }
    }

    func testNativeBaselineStillMatchesCoreTextFormula() {
        for size: CGFloat in [10, 13, 17, 24] {
            let reference = NSFont.systemFont(ofSize: size)
            let referenceHeight = floor(CTFontGetAscent(reference) + CTFontGetDescent(reference))
            for name in ["AvenirNext-Regular", "Verdana", "Georgia", "Menlo-Regular", reference.fontName] {
                guard let font = NSFont(name: name, size: size) else { continue }
                let height = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
                let cap = CTFontGetCapHeight(font)
                XCTAssertEqual(LoomTextBaseline.lineHeight(font), height)
                XCTAssertEqual(LoomTextBaseline.capHeight(font), cap)
                let keep = font.fontName.hasPrefix(".") || CTFontGetSymbolicTraits(font).contains(.traitMonoSpace) || cap <= 0
                for spacing in [floor(height * 0.12), 3, 5] {
                    let referenceSpacing = spacing == floor(height * 0.12) ? floor(referenceHeight * 0.12) : spacing
                    let referenceCentre = referenceHeight - 2 * referenceSpacing - CTFontGetCapHeight(reference) / 2 - (referenceHeight + referenceSpacing) / 2
                    let baseline = ((height + spacing) / 2 + referenceCentre + cap / 2).rounded()
                    let expected = keep ? 0 : baseline - (height - 2 * spacing)
                    XCTAssertEqual(LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing), expected, name)
                }
            }
        }
    }

    func testLiftMovesEveryLineOfAParagraphTogether() throws {
        let family = try XCTUnwrap(family("AvenirNext-Regular", "AvenirNext-Bold"))
        var theme = LoomTheme.light
        theme.fontFamily = family
        let system = TextSystem(theme: theme)
        var font = FontSpec()
        font.size = 13
        let box = try XCTUnwrap(system.box(for: TextKey(text: "one two three four five six seven eight nine ten", font: font, lineLimit: 0, align: .start, strike: false, underline: false), width: 60))
        XCTAssertGreaterThan(box.lines.count, 2)
        let avenir = theme.font(font)
        let height = floor(CTFontGetAscent(avenir) + CTFontGetDescent(avenir))
        let spacing = floor(height * 0.12)
        XCTAssertEqual(box.origins[0].y, LoomTextBaseline.first(avenir))
        for i in 1..<box.origins.count {
            XCTAssertEqual(box.origins[i].y - box.origins[i - 1].y, height + spacing, accuracy: 1, "line \(i) keeps the pitch")
        }
        XCTAssertEqual(box.size.height, CGFloat(box.lines.count) * (height + spacing), accuracy: 1, "the box keeps its height")
    }
}

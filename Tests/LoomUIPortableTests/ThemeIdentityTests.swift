import LoomCore
import XCTest
@testable import LoomUI

private extension LoomTheme {
    func with(_ change: (inout LoomTheme) -> Void) -> LoomTheme {
        var copy = self
        change(&copy)
        return copy
    }
}

final class ThemeIdentityTests: XCTestCase {
    private let accent = LoomColor.loomSRGB(red: 0, green: 0.5, blue: 1, alpha: 1)
    private var theme: LoomTheme {
        LoomTheme(colors: ["text": .black, "accent": accent], fontSizes: ["body": (13, "regular"), "title": (20, "semibold")], isDark: false)
    }

    func testTheIdentityDoesNotDependOnTheOrderOfColorsAndFonts() {
        var reordered = LoomTheme(colors: [:], fontSizes: [:], isDark: false)
        for index in 0..<40 { reordered.colors["extra\(index)"] = .white }
        reordered.colors["accent"] = accent
        reordered.colors["text"] = .black
        for index in 0..<40 { reordered.colors["extra\(index)"] = nil }
        reordered.fontSizes["title"] = (20, "semibold")
        reordered.fontSizes["body"] = (13, "regular")
        XCTAssertEqual(reordered.identity, theme.identity)
        XCTAssertTrue(reordered.samePalette(theme))
    }

    func testEveryInputChangesTheIdentity() {
        let base = theme
        let changed = [
            base.with { $0.colors["text"] = LoomTheme.rgb(0, 0.5) }, base.with { $0.colors["text"] = nil },
            base.with { $0.colors = ["text": accent, "accent": .black] },
            base.with { $0.fontSizes["body"] = (14, "regular") }, base.with { $0.fontSizes["body"] = (13, "bold") },
            base.with { $0.nativeFonts["body"] = .systemFont(ofSize: 13) }, base.with { $0.isDark = true },
            base.with { $0.colorFilter = LoomColorFilter(saturation: 0.5) }, base.with { $0.fontFamily = .system },
        ]
        XCTAssertEqual(Set(changed.map(\.identity) + [base.identity]).count, changed.count + 1)
        for theme in changed { XCTAssertFalse(theme.samePalette(base)) }
    }

    func testThemesWithTheSameIdentityStillDifferByScaleSymbolsIconsAndSegments() throws {
        let icons = try LoomIconSet(bytes: LoomVectorTable.encode([LoomVectorTable.Entry]()))
        let base = theme.with { $0.icons = icons }
        let segments = LoomCompactSegmentStyle(height: 24, fontSize: 12, minimumSlotWidth: 10, titleInset: 2, selectionInset: 1,
                                               springDuration: 0.2, track: .token("track"), selection: .token("active"), inactiveText: .token("text"))
        let changed = [base.with { $0.symbolsOnly = true }, base.with { $0.imageScale = 2 }, base.with { $0.icons = LoomIconSet(table: icons.table) }, base.with { $0.compactSegmentStyle = segments }]
        for theme in changed {
            XCTAssertEqual(theme.identity, base.identity)
            XCTAssertFalse(theme.samePalette(base))
        }
        XCTAssertTrue(base.samePalette(theme.with { $0.icons = icons }))
    }

    func testFontSizesCompareSizeWeightAndNames() {
        let sizes: LoomThemeIdentity.FontSizes = ["body": (13, "regular")]
        XCTAssertTrue(LoomThemeIdentity.sameSizes(sizes, ["body": (13, "regular")]))
        XCTAssertFalse(LoomThemeIdentity.sameSizes(sizes, ["body": (13, "bold")]))
        XCTAssertFalse(LoomThemeIdentity.sameSizes(sizes, ["title": (13, "regular")]))
        XCTAssertFalse(LoomThemeIdentity.sameSizes(sizes, [:]))
        XCTAssertFalse(LoomThemeIdentity.sameSizes([:], sizes))
    }
}

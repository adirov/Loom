@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class ThemeWallpaperTests: OpenStageTestCase {
    private let size = CGSize(width: 120, height: 100)
    private let names = ["#7FA381", "#FFF5C5", "#336F55", "#FBE37D"]
    private let colors = [0x7FA381, 0xFFF5C5, 0x336F55, 0xFBE37D].map { LoomTheme.rgb($0) }

    private func theme(_ wallpaper: LoomWallpaperMode?, phase: Int = 0, over base: LoomTheme = .light) -> LoomTheme {
        var theme = base
        (theme.wallpaper, theme.wallpaperPhase) = (wallpaper, phase)
        return theme
    }

    private func view(_ theme: LoomTheme, _ options: String = "") throws -> LoomView {
        let source = "ZStack { Rect().gradient(type: \"wallpaper\"\(options)).fillWidth().fillHeight() }.fillWidth().fillHeight()"
        return LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
    }

    private func shot(_ view: LoomView, steps: [Options.Step] = []) throws -> Data {
        let window = LoomViewWindow(size: size)
        window.root.addSubview(view)
        let stage = try DesktopStage(window, title: "Wallpaper")
        stage.show()
        defer { view.removeFromSuperview() }
        return try pictureData(stage.screen, ["--scale", "1"], steps: steps)
    }

    private func list(_ count: Int) -> String { "[" + names.prefix(count).map { "\"\($0)\"" }.joined(separator: ", ") + "]" }

    private func stripes(padding: Int = 0) throws -> LoomPixelImage {
        let row = (0..<8).flatMap { $0 % 4 < 2 ? [0, 90, 200, 255] : [0, 0, 0, 0] as [UInt8] } + [UInt8](repeating: 255, count: padding)
        return try XCTUnwrap(LoomPixelImage(width: 8, height: 10, bytesPerRow: row.count, pixels: (0..<10).flatMap { _ in row }))
    }

    private func pattern(_ image: LoomPixelImage, colors count: Int = 2, intensity: CGFloat = 60) -> LoomWallpaperMode {
        .pattern(image, size: CGSize(width: 40, height: 50), colors: Array(colors.prefix(count)), intensity: intensity, rotation: 90)
    }

    func testAWallpaperWithoutColorsIsTheWallpaperOfTheTheme() throws {
        let card = try shot(view(.light))
        XCTAssertEqual(card, try shot(view(.light, ", colors: [\"card\"]")))
        for count in [1, 2, 4] {
            let own = try shot(view(.light, ", colors: \(list(count)), rotation: 90, phase: 3"))
            XCTAssertNotEqual(own, card)
            XCTAssertEqual(try shot(view(theme(.gradient(colors.prefix(count).compactMap { $0.copy(alpha: 0.5) }, rotation: 90), phase: 3))), own, "\(count) colors")
        }
    }

    func testAnOpenPageTurnsToTheNextPhaseInSteps() throws {
        let shown = try view(theme(.gradient(colors, rotation: 0), phase: 1)), first = try shot(shown)
        shown.theme = theme(.gradient(colors, rotation: 0), phase: 3)
        let pictures = try [0.08, 1].map { try shot(shown, steps: [.wait($0)]) }
        XCTAssertEqual(Set(pictures + [first]).count, 3)
        XCTAssertEqual(pictures[1], try shot(view(theme(.gradient(colors, rotation: 0), phase: 3))))
    }

    func testAPatternOfTheThemeIsThePatternOfTheDocument() throws {
        let image = try stripes(), padded = try stripes(padding: 8)
        for (base, count) in [(.light, 2), (.dark, 2), (.light, 0)] as [(LoomTheme, Int)] {
            var named = base
            named.images = { $0 == "stripes" ? image : nil }
            let own = try shot(view(named, ", colors: \(list(count)), rotation: 90, pattern: \"stripes\", patternSize: [40, 50], intensity: 60"))
            XCTAssertNotEqual(own, try shot(view(theme(.gradient(Array(colors.prefix(count)), rotation: 90), over: base))))
            for picture in [image, padded] {
                let view = try view(theme(pattern(picture, colors: count), over: base))
                for _ in 0..<2 { XCTAssertEqual(try shot(view), own) }
            }
        }
    }

    func testANewThemeShowsItsWallpaperAndIsAskedOnce() throws {
        let view = try view(theme(.color(colors[0])))
        _ = try shot(view)
        var next = theme(.color(colors[0])), asked = 0, color = colors[1]
        next.wallpaperProvider = {
            asked += 1
            return (.color(color), 0)
        }
        view.theme = next
        let second = try shot(view)
        XCTAssertEqual(second, try shot(self.view(.light, ", colors: [\"\(names[1])\"]")))
        color = colors[2]
        XCTAssertEqual(try shot(view), second)
        XCTAssertEqual(asked, 1)
        view.theme = next
        XCTAssertEqual(try shot(view), try shot(self.view(.light, ", colors: [\"\(names[2])\"]")))
    }

    func testThePictureOfAPatternIsKeptWhileItIsShown() throws {
        let image = try stripes(), view = try view(.light), screen = try XCTUnwrap(view.surface as? Screen)
        func picture(_ theme: LoomTheme) -> OwnedDerivedImage? {
            view.theme = theme
            _ = screen.painter.paint(screen.session.layout(in: size), size: size, background: .clear)
            return screen.painter.themePattern?.picture
        }
        let first = try XCTUnwrap(picture(theme(pattern(image))))
        XCTAssertTrue(picture(theme(pattern(image, intensity: 30))) === first)
        XCTAssertFalse(try XCTUnwrap(picture(theme(pattern(stripes())))) === first)
        XCTAssertNil(picture(theme(.color(colors[0]))))
    }

    func testThePictureOfAPatternPaintedAfterItsDocumentIsKept() throws {
        let area = CGRect(origin: .zero, size: size)
        for way in ["above host views", "between host views", "in another host"] {
            let view = try view(theme(pattern(stripes(), colors: 4)), way == "above host views" ? ").aboveNatives(" : ""), screen = try XCTUnwrap(view.surface as? Screen)
            let painter = screen.painter, root = screen.session.layout(in: size), paper = try XCTUnwrap(root.children.first)
            painter.holdsRaised = way == "above host views"
            painter.holdsContent = way == "between host views"
            painter.presentedElements = { way == "in another host" ? [paper] : [] }
            _ = painter.paint(root, size: size, background: .clear)
            XCTAssertNil(painter.themePattern, way)
            painter.paintLifted(on: Canvas())
            painter.paintRaised(on: Canvas())
            if painter.isPresented(paper) {
                let presented = RaisedLayer.Presented(element: paper, origin: .zero, isForeground: false, parts: Painter.RaisedParts(), takes: { _ in false })
                _ = painter.paint(presented, in: area, Radii(), on: Canvas())
            }
            let picture = try XCTUnwrap(painter.themePattern?.picture), motion = try XCTUnwrap(painter.wallpapers.first?.value)
            _ = painter.paint(root, size: size, background: .clear)
            XCTAssertTrue(painter.themePattern?.picture === picture && painter.wallpapers.first?.value === motion, way)
        }
    }

    func testASplitShowsItsWallpaper() throws {
        let split = LoomSplit(frame: CGRect(origin: .zero, size: size)), empty = try shot(split.view)
        split.wallpaperPhase = 3
        for count in [4, 2] {
            split.wallpaper = .gradient(Array(colors.prefix(count)), rotation: 0)
            XCTAssertEqual(try shot(split.view), try shot(view(.light, ", colors: \(list(count)), phase: 3")), "\(count) colors")
        }
        split.wallpaper = nil
        XCTAssertEqual(try shot(split.view), empty)
    }
}

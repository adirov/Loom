@testable import LoomCore
@testable import LoomUI
import XCTest

final class ThemeBindingsTests: XCTestCase {
    private final class Layer: LoomThemeBoundLayer {
        var owner: Element?
        var themeSlot: Int32 = -1
        var themeBits: ThemeBits = []

        init(_ owner: Element? = nil) { self.owner = owner }
    }

    private let bindings = LoomThemeBindings<Layer>()

    private func element(_ kind: NodeKind, _ children: [Element] = [], hidden: Bool = false) -> Element {
        let element = Element(node: 0, kind: kind)
        element.children = children
        for child in children { child.parent = element }
        element.updateStyle { $0.hidden = hidden }
        element.dirty = []
        return element
    }

    private func bound(_ count: Int, _ bits: ThemeBits = .base) -> [Layer] {
        (0..<count).map { _ in
            let layer = Layer(element(.rect))
            bindings.bind(layer, bits, keeping: [])
            return layer
        }
    }

    private func slots(of layers: [Layer]) -> [Int32] { layers.map(\.themeSlot) }

    func testAViewKeepsItsPlaceWhateverItReadsFromTheTheme() {
        let layers = bound(2)
        XCTAssertEqual(slots(of: layers), [0, 1])
        bindings.bind(layers[0], [], keeping: [])
        XCTAssertEqual(layers[0].themeBits, [])
        bindings.bind(layers[0], .border, keeping: [])
        XCTAssertEqual(layers[0].themeBits, .border)
        XCTAssertEqual(slots(of: layers), [0, 1])
        XCTAssertEqual(bindings.slots.count, 2)
    }

    func testAViewThatReadsNothingFromTheThemeTakesNoPlace() {
        let layer = Layer(element(.vstack))
        bindings.bind(layer, [], keeping: [.group, .hosted])
        XCTAssertEqual(layer.themeSlot, -1)
        XCTAssertTrue(bindings.isEmpty)
    }

    func testANewPaintKeepsOnlyThePartsItDoesNotDecide() {
        let layer = Layer(element(.media))
        bindings.bind(layer, [.base, .hosted, .group], keeping: [])
        bindings.bind(layer, .configure, keeping: [.group, .hosted])
        XCTAssertEqual(layer.themeBits, [.configure, .group, .hosted])
    }

    func testFreePlacesAreRemovedOnceTheyAreMoreThanHalf() {
        let layers = bound(6)
        for index in [0, 2, 3] { bindings.unbind(layers[index]) }
        bindings.compact()
        XCTAssertEqual(slots(of: layers), [-1, 1, -1, -1, 4, 5], "half of the places may stay free")
        XCTAssertEqual(layers[0].themeBits, [])
        bindings.unbind(layers[4])
        bindings.compact()
        XCTAssertEqual(slots(of: layers), [-1, 0, -1, -1, -1, 1])
        XCTAssertTrue(bindings.slots.elementsEqual([layers[1], layers[5]], by: { $0 === $1 }))
        XCTAssertEqual(slots(of: bound(1)), [2])
        bindings.unbind(layers[1])
        bindings.compact()
        XCTAssertEqual(bindings.slots.count, 3, "the count of free places starts again")
    }

    func testAThemeChangeReachesTheBoundViewsThatAreStillShown() {
        let layers = bound(5, [.base, .border])
        layers[1].owner = nil
        bindings.bind(layers[2], [], keeping: [])
        bindings.unbind(layers[3])
        bindings.bind(layers[4], [.configure, .effects, .shader], keeping: [])
        var repainted: [ThemeBits] = []
        let result = bindings.recolor { layer, element, bits in
            XCTAssertTrue(layer.owner === element)
            repainted.append(bits)
            return layer !== layers[4]
        }
        XCTAssertEqual(repainted, [[.base, .border], [.configure, .effects, .shader]])
        XCTAssertEqual(result.layers, 2)
        XCTAssertEqual(result.properties, 5)
        XCTAssertEqual(result.reshaped, 1)
    }

    func testViewsBoundOrFreedDuringAThemeChangeAreLeftOut() {
        let layers = bound(3)
        var repainted: [Int32] = []
        let result = bindings.recolor { layer, _, _ in
            repainted.append(layer.themeSlot)
            if layer === layers[0] {
                bindings.unbind(layers[1])
                _ = bound(1)
            }
            return true
        }
        XCTAssertEqual(repainted, [0, 2])
        XCTAssertEqual(result.layers, 2)
        XCTAssertEqual(bindings.slots.count, 4)
    }

    func testAColorIsLiteralWhenNoPartOfItComesFromTheTheme() {
        let red = ColorRef.rgba(0xff0000ff), accent = ColorRef.token("accent")
        for color in [red, .alpha(red, 0.5), .fixed(.alpha(red, 0.5), 0.2), .mix(red, red, 0.5), .mixColors(red, red, 0.5), .mixHSB(red, red, 0.5)] {
            XCTAssertTrue(color.isLiteral, "\(color)")
        }
        for color in [accent, .themed(red, red), .shade(red, 0.2), .alpha(accent, 0.5), .fixed(accent, 0.2), .mix(red, accent, 0.5), .mixColors(accent, red, 0.5), .mixHSB(red, accent, 0.5)] {
            XCTAssertFalse(color.isLiteral, "\(color)")
        }
    }

    func testATextThatCannotTakeTheNewColorsIsLaidOutAgain() {
        let text = element(.text), page = element(.vstack, [text]), shape = element(.rect)
        page.needsLayout = false
        page.subtreeNeedsLayout = false
        XCTAssertTrue(LoomThemedText.keepsLines(text) { _ in true })
        XCTAssertFalse(page.subtreeNeedsLayout)
        XCTAssertEqual(text.dirty, [])
        XCTAssertFalse(LoomThemedText.keepsLines(text) { _ in false })
        XCTAssertTrue(page.subtreeNeedsLayout)
        XCTAssertEqual(text.dirty, .layout)
        XCTAssertTrue(LoomThemedText.keepsLines(shape) { _ in
            XCTFail("only texts have lines")
            return false
        })
    }

    func testAFlatPictureAsksEveryShownTextInIt() {
        let first = element(.text), last = element(.text), nested = element(.hstack, [element(.rect), last]), hidden = element(.text, hidden: true)
        let below = element(.text), row = element(.hstack, [first, hidden, element(.vstack, [below], hidden: true), nested])
        var asked: [Element] = []
        func keepsLines(except stuck: Element?) -> Bool {
            asked = []
            return LoomThemedText.keepsAllLines(in: row) { text in
                asked.append(text)
                return text !== stuck
            }
        }
        XCTAssertTrue(keepsLines(except: nil))
        XCTAssertTrue(keepsLines(except: hidden))
        XCTAssertFalse(keepsLines(except: first))
        XCTAssertTrue(asked.elementsEqual([first, last], by: ===), "a later text is asked too")
        XCTAssertEqual([first, last, hidden, below].map(\.dirty), [.layout, [], [], []])
        XCTAssertFalse(keepsLines(except: last))
        XCTAssertEqual(last.dirty, .layout)
    }
}

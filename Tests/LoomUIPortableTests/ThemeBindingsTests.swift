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

    private func element(_ kind: NodeKind, _ children: [Element] = []) -> Element {
        let element = Element(node: 0, kind: kind)
        element.children = children
        for child in children { child.parent = element }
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
}

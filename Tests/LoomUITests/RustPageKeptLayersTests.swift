#if DEBUG && os(macOS)
import AppKit
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RustPageKeptLayersTests: RustPageTestCase {
    private let photo = """
    state side = 40
    state name = "peer:1"
    state ink = "#ff0000"
    state fog = 0
    VStack { Image(name).frame(width: side, height: side).cornerRadius(side / 2).color(ink).blur(fog) }.fillWidth().fillHeight()
    """

    private func layers<Kind: CALayer>(_ kind: Kind.Type, in root: CALayer?) -> [Kind] {
        guard let root else { return [] }
        return ([root as? Kind].compactMap { $0 }) + (root.sublayers ?? []).flatMap { layers(kind, in: $0) }
    }

    private func page(_ hand: Hand) -> CALayer? { hand.view.rustPage?.shownContent ?? hand.view.layer }

    private func play(_ source: FakeImageSource, isRust: Bool, _ change: (Hand, ImageLayer) throws -> Void) throws {
        _ = try playInEngine(isRust: isRust, photo, size: CGSize(width: 120, height: 120), images: source) { hand in
            let layer = try XCTUnwrap(layers(ImageLayer.self, in: page(hand)).first)
            XCTAssertTrue(layer.contents as AnyObject? === FakeImageSource.image("peer:1"))
            source.synchronous = false
            try change(hand, layer)
        }
    }

    private func set(_ name: String, _ value: Value, in hand: Hand) {
        hand.view.runtime.set(name, value)
        hand.view.updateNow()
        CATransaction.flush()
    }

    private func shown(_ hand: Hand) -> [ImageLayer] { layers(ImageLayer.self, in: page(hand)) }

    func testAPictureStaysWhileItsNewSizeLoads() throws {
        for isRust in [false, true] {
            let source = FakeImageSource(), larger = FakeImageSource.image("peer:a larger one")
            try play(source, isRust: isRust) { hand, layer in
                let loads = source.loads.count
                set("side", .int(48), in: hand)
                XCTAssertEqual(shown(hand).map(ObjectIdentifier.init), [ObjectIdentifier(layer)], "Rust \(isRust)")
                XCTAssertTrue(layer.contents as AnyObject? === FakeImageSource.image("peer:1"), "Rust \(isRust)")
                XCTAssertEqual(layer.bounds.size, CGSize(width: 48, height: 48))
                XCTAssertEqual(source.loads.count, loads + 1)
                try XCTUnwrap(source.loads.last).update(larger, false)
                XCTAssertTrue(shown(hand).first?.contents as AnyObject? === larger, "Rust \(isRust)")
            }
        }
    }

    func testANewColorAsksForNoPicture() throws {
        for isRust in [false, true] {
            let source = FakeImageSource()
            try play(source, isRust: isRust) { hand, layer in
                let loads = source.loads.count
                set("ink", .string("#00ff00"), in: hand)
                XCTAssertEqual(source.loads.count, loads, "Rust \(isRust)")
                XCTAssertTrue(shown(hand).first === layer, "Rust \(isRust)")
                XCTAssertNotNil(layer.contents, "Rust \(isRust)")
            }
        }
    }

    func testAnotherPictureLeavesNothingOfTheOldOne() throws {
        for isRust in [false, true] {
            for fails in [false, true] {
                let source = FakeImageSource()
                try play(source, isRust: isRust) { hand, _ in
                    let old = source.loads.count, live = source.live
                    set("name", .string("peer:other"), in: hand)
                    XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true], "Rust \(isRust)")
                    XCTAssertEqual(source.live, live, "Rust \(isRust)")
                    source.loads[old - 1].update(FakeImageSource.image("peer:1"), false)
                    XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true], "Rust \(isRust)")
                    let next = fails ? nil : FakeImageSource.image("peer:other")
                    try XCTUnwrap(source.loads.last).update(next, false)
                    XCTAssertTrue(shown(hand).first?.contents as AnyObject? === next, "Rust \(isRust) \(fails)")
                }
            }
        }
    }

    func testAPictureGoesWhenItsNewSizeFails() throws {
        for isRust in [false, true] {
            let source = FakeImageSource()
            try play(source, isRust: isRust) { hand, _ in
                set("side", .int(48), in: hand)
                try XCTUnwrap(source.loads.last).update(nil, false)
                XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true], "Rust \(isRust)")
            }
        }
    }

    func testAnotherSourceReplacesThePicture() throws {
        for isRust in [false, true] {
            let source = FakeImageSource(), other = FakeImageSource()
            other.synchronous = false
            try play(source, isRust: isRust) { hand, _ in
                hand.view.images = other
                set("side", .int(48), in: hand)
                XCTAssertEqual(source.live, 0, "Rust \(isRust)")
                XCTAssertGreaterThan(other.live, 0, "Rust \(isRust)")
                XCTAssertFalse(shown(hand).contains { $0.contents as AnyObject? === FakeImageSource.image("peer:1") }, "Rust \(isRust)")
                let next = FakeImageSource.image("peer:from the other source")
                try XCTUnwrap(other.loads.last).update(next, false)
                XCTAssertTrue(shown(hand).first?.contents as AnyObject? === next, "Rust \(isRust)")
            }
        }
    }

    func testControlsKeepTheirLayersWhenTheirValuesChange() throws {
        let controls = [
            "RadialProgress(\"fetching\", progress: 0.1 + 0.1 * step, badge: [30, 30, 8, 8]).frame(width: 40, height: 40).background(\"#00000099\")",
            "KeyEntry(text: \"1\\(step)\", selection: [0, 0]).frame(width: 200, height: 40)",
            "Chart(type: .line, series: [[\"id\": \"a\", \"color\": \"#ff0000\", \"values\": [1, 3, 2, 5 + step]]], x: [1, 2, 3, 4], animated: false).frame(width: 200, height: 120)",
        ]
        for control in controls {
            let source = "state step = 0\nVStack { \(control) }.fillWidth().fillHeight()"
            for isRust in [false, true] {
                _ = try playInEngine(isRust: isRust, source, size: CGSize(width: 220, height: 200)) { hand in
                    let before = layers(CALayer.self, in: page(hand)).map(ObjectIdentifier.init)
                    for step in 1 ... 3 {
                        set("step", .int(step), in: hand)
                        XCTAssertEqual(Set(before).subtracting(layers(CALayer.self, in: page(hand)).map(ObjectIdentifier.init)).count, 0, "Rust \(isRust) \(control.prefix(12)) \(step)")
                    }
                }
            }
        }
    }

    func testARingMovesToItsNextIconAsInSwift() throws {
        let source = "state step = 0\nVStack { RadialProgress(step == 0 ? \"download\" : \"play\", progress: 0.4, badge: [30, 30, 8, 8]).frame(width: 40, height: 40).background(\"#00000099\") }.fillWidth().fillHeight()"
        for isRust in [false, true] {
            _ = try playInEngine(isRust: isRust, source, size: CGSize(width: 80, height: 80)) { hand in
                set("step", .int(1), in: hand)
                var pictures = Set<ObjectIdentifier>(), held: [AnyObject] = []
                for _ in 0 ..< 20 {
                    for picture in layers(CALayer.self, in: page(hand)).compactMap({ $0.contents as AnyObject? }) where pictures.insert(ObjectIdentifier(picture)).inserted { held.append(picture) }
                    RunLoop.main.run(until: Date().addingTimeInterval(0.02))
                }
                XCTAssertGreaterThan(held.count, 3, "Rust \(isRust)")
            }
        }
    }
}
#endif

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

    private func play(_ source: FakeImageSource, _ change: (Hand, ImageLayer) throws -> Void) throws {
        _ = try playPage(photo, size: CGSize(width: 120, height: 120), images: source) { hand in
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

    func testTextAlongAPathTurnsAndMovesOnWhenItsColorAndSizeChange() throws {
        TextLayer.reducesMotion = { false }
        defer { TextLayer.reducesMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion } }
        let ring = """
        state ink = "#ff0000"
        state side = 200
        ZStack(alignment: .topLeading) { Text("UQAR EBVW ERER ERER").font(size: 13).color(ink).lineLimit(1).frame(width: side, height: 200).alongPath(rect: [10, 10, 180, 180], radius: 34, speed: 60, repeat: 2) }
        """
        _ = try playPage(ring, size: CGSize(width: 240, height: 220)) { hand in
            let layer = try XCTUnwrap(layers(TextLayer.self, in: page(hand)).first), letters = try XCTUnwrap(layer.pathLetters)
            XCTAssertGreaterThan(Set(letters.clusters.map { atan2($0.layer.transform.m12, $0.layer.transform.m11).rounded() }).count, 2)
            XCTAssertGreaterThan(Set(letters.clusters.map { $0.layer.position.y.rounded() }).count, 8)
            var before = letters
            for (name, value) in [("ink", Value.string("#00ff00")), ("side", .int(210))] {
                hand.showFrame()
                let travelled = try XCTUnwrap(before.travelled(XCTUnwrap(before.placed)))
                set(name, value, in: hand)
                let now = try XCTUnwrap(layers(TextLayer.self, in: page(hand)).first?.pathLetters)
                XCTAssertFalse(now === before, name)
                XCTAssertGreaterThanOrEqual(now.carried, travelled, name)
                XCTAssertLessThan(now.carried, travelled + 60, name)
                XCTAssertNotNil(now.clusters.first?.layer.animation(forKey: TextPathLetters.animationKey), name)
                before = now
            }
            XCTAssertEqual(layers(TextLayer.self, in: page(hand)).map(ObjectIdentifier.init), [ObjectIdentifier(layer)])
            TextLayer.reducesMotion = { true }
            hand.view.rustPage?.reducesMotion.toggle()
            XCTAssertNil(layer.pathLetters?.clusters.first?.layer.animation(forKey: TextPathLetters.animationKey))
        }
    }

    func testAPictureStaysWhileItsNewSizeLoads() throws {
        let source = FakeImageSource(), larger = FakeImageSource.image("peer:a larger one")
        try play(source) { hand, layer in
            let loads = source.loads.count
            set("side", .int(48), in: hand)
            XCTAssertEqual(shown(hand).map(ObjectIdentifier.init), [ObjectIdentifier(layer)])
            XCTAssertTrue(layer.contents as AnyObject? === FakeImageSource.image("peer:1"))
            XCTAssertEqual(layer.bounds.size, CGSize(width: 48, height: 48))
            XCTAssertEqual(source.loads.count, loads + 1)
            try XCTUnwrap(source.loads.last).update(larger, false)
            XCTAssertTrue(shown(hand).first?.contents as AnyObject? === larger)
        }
    }

    func testANewColorAsksForNoPicture() throws {
        let source = FakeImageSource()
        try play(source) { hand, layer in
            let loads = source.loads.count
            set("ink", .string("#00ff00"), in: hand)
            XCTAssertEqual(source.loads.count, loads)
            XCTAssertTrue(shown(hand).first === layer)
            XCTAssertNotNil(layer.contents)
        }
    }

    func testAnotherPictureLeavesNothingOfTheOldOne() throws {
        for fails in [false, true] {
            let source = FakeImageSource()
            try play(source) { hand, _ in
                let old = source.loads.count, live = source.live
                set("name", .string("peer:other"), in: hand)
                XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true])
                XCTAssertEqual(source.live, live)
                source.loads[old - 1].update(FakeImageSource.image("peer:1"), false)
                XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true])
                let next = fails ? nil : FakeImageSource.image("peer:other")
                try XCTUnwrap(source.loads.last).update(next, false)
                XCTAssertTrue(shown(hand).first?.contents as AnyObject? === next, "\(fails)")
            }
        }
    }

    func testAPictureGoesWhenItsNewSizeFails() throws {
        let source = FakeImageSource()
        try play(source) { hand, _ in
            set("side", .int(48), in: hand)
            try XCTUnwrap(source.loads.last).update(nil, false)
            XCTAssertEqual(shown(hand).map { $0.contents == nil }, [true])
        }
    }

    func testAnotherSourceReplacesThePicture() throws {
        let source = FakeImageSource(), other = FakeImageSource()
        other.synchronous = false
        try play(source) { hand, _ in
            hand.view.images = other
            set("side", .int(48), in: hand)
            XCTAssertEqual(source.live, 0)
            XCTAssertGreaterThan(other.live, 0)
            XCTAssertFalse(shown(hand).contains { $0.contents as AnyObject? === FakeImageSource.image("peer:1") })
            let next = FakeImageSource.image("peer:from the other source")
            try XCTUnwrap(other.loads.last).update(next, false)
            XCTAssertTrue(shown(hand).first?.contents as AnyObject? === next)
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
            _ = try playPage(source, size: CGSize(width: 220, height: 200)) { hand in
                let before = layers(CALayer.self, in: page(hand)).map(ObjectIdentifier.init)
                for step in 1 ... 3 {
                    set("step", .int(step), in: hand)
                    XCTAssertEqual(Set(before).subtracting(layers(CALayer.self, in: page(hand)).map(ObjectIdentifier.init)).count, 0, "\(control.prefix(12)) \(step)")
                }
            }
        }
    }

    func testARingMovesToItsNextIconAsInSwift() throws {
        let source = "state step = 0\nVStack { RadialProgress(step == 0 ? \"download\" : \"play\", progress: 0.4, badge: [30, 30, 8, 8]).frame(width: 40, height: 40).background(\"#00000099\") }.fillWidth().fillHeight()"
        _ = try playPage(source, size: CGSize(width: 80, height: 80)) { hand in
            set("step", .int(1), in: hand)
            var pictures = Set<ObjectIdentifier>(), held: [AnyObject] = []
            for _ in 0 ..< 20 {
                for picture in layers(CALayer.self, in: page(hand)).compactMap({ $0.contents as AnyObject? }) where pictures.insert(ObjectIdentifier(picture)).inserted { held.append(picture) }
                RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            }
            XCTAssertGreaterThan(held.count, 3)
        }
    }
}
#endif

@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class BlendReachTests: XCTestCase {
    private static let hole = "component Hole(size) { Circle().fill(\"#000000\").frame(width: size, height: size).blend(\"destinationOut\") }\n"
    private static let box = "Rect().fill(\"#ff0000\").frame(width: 24, height: 24)"
    private static let size = CGSize(width: 120, height: 120)

    private func shot(_ source: String, child: String? = nil, listed: Bool = true, steps: Int = 0,
                      change: @escaping (Screen, Int) -> Void = { _, _ in }) throws -> (picture: Data, listed: Int) {
        func open(_ source: String) throws -> Screen {
            let screen = try Screen(document: LoomCompiler.compile(Self.hole + source), title: "", size: Self.size, state: [:])
            screen.painter.reusesChildren = listed
            return screen
        }
        let screen = try open(source), hosted = try child.map(open)
        screen.embedded = { $0 == "screen:child" ? hosted : nil }
        let picture = try film(screen, Self.size, 2, steps: steps) { change(screen, $0) }
        return (picture, try [screen, hosted].compactMap { $0 }.reduce(0) { result, view in
            var reply = view.hostedPage?.observe([.string("listedChildren")])
            return result + (view.drawsRustPage ? try XCTUnwrap(reply?.count()) : view.painter.listed)
        })
    }

    private func assertSameAsTheLongWay(_ name: String, _ document: @escaping (String) -> String, child: ((String) -> String)? = nil, steps: [Int] = [0],
                                        change: @escaping (Screen, Int) -> Void = { _, _ in }, file: StaticString = #filePath, line: UInt = #line) throws -> [Data] {
        let mark = "if no { Rect().blend(\"destinationOut\") }"
        func made(_ marker: String, listed: Bool, steps: Int) throws -> (picture: Data, listed: Int) {
            try shot("state no = false\n" + document(marker), child: child.map { "state no = false\n" + $0(marker) }, listed: listed, steps: steps, change: change)
        }
        return try steps.map { steps in
            let long = try made(mark, listed: false, steps: steps)
            var shortest = 0
            for marker in ["", mark] {
                for listed in [true, false] {
                    let other = try made(marker, listed: listed, steps: steps)
                    XCTAssertEqual(other.picture, long.picture, "\(name), step \(steps), marker \(!marker.isEmpty), listed \(listed)", file: file, line: line)
                    if !listed { XCTAssertEqual(other.listed, 0, file: file, line: line) }
                    if marker.isEmpty, listed { shortest = other.listed }
                }
            }
            XCTAssertGreaterThan(shortest, try made(mark, listed: true, steps: steps).listed, "\(name): containers without a blend keep the short way", file: file, line: line)
            return long.picture
        }
    }

    private func plain(_ m: String) -> String { "VStack(spacing: 2) { \(m) HStack(spacing: 2) { \(m) Rect().fill(\"#00ff00\").frame(width: 10, height: 6) Text(\"plain\") } }" }

    func testOnlyAContainerThatHoldsACutLeavesTheShortWay() throws {
        func listed(_ view: String) throws -> Int {
            try shot("state effect = \"normal\"\nstate on = false\nZStack { VStack { HStack { ZStack { \(Self.box) \(view) } } \(plain("")) } }").listed
        }
        let without = try listed("Circle().frame(width: 8, height: 8)"), perContainer = try listed("ZStack { Circle().frame(width: 8, height: 8) }") - without
        XCTAssertGreaterThan(perContainer, 0)
        XCTAssertEqual(try listed("Circle().frame(width: 8, height: 8).blend(\"multiply\")"), without)
        for view in ["Hole(size: 8)", "if on { Hole(size: 8) }", "for n in [1] key n { Circle().frame(width: 8, height: 8).blend(effect) }"] {
            XCTAssertEqual(try listed(view), without - perContainer, view)
        }
    }

    func testAViewThatComesAndGoesUnderPlainContainersCutsAsOnTheLongWay() throws {
        func document(_ m: String) -> String {
            """
            state on = false
            state effect = "normal"
            ZStack(alignment: "topLeading") { \(m)
                VStack(spacing: 4) { \(m)
                    HStack(spacing: 4) { \(m)
                        ZStack { \(m) \(Self.box) if on { Hole(size: 16) } }
                        ZStack { \(m) \(Self.box) for n in [1] key n { Circle().fill("#000000").frame(width: 12, height: 12).blend(effect) } }
                        ZStack { \(m) \(Self.box) if on { if on { Hole(size: 8) } } }
                    }
                    \(plain(m))
                }
            }.frame(width: 120, height: 120).background("#0000ff")
            """
        }
        let pictures = try assertSameAsTheLongWay("coming and going", document, steps: [0, 1, 2, 3]) { screen, step in
            screen.change(0) { runtime in
                if step != 1 { runtime.set("on", .bool(step == 0)) }
                if step == 1 { runtime.set("effect", "destinationOut") }
            }
        }
        for (before, after) in zip(pictures, pictures.dropFirst()) { XCTAssertNotEqual(before, after) }
    }

    func testWhatChangesBelowABlendedViewIsMixedAfresh() throws {
        func document(_ m: String) -> String {
            """
            state tint = "#ff0000"
            ZStack(alignment: "topLeading") { \(m)
                HStack(spacing: 0) { \(m) Rect().fill(tint).frame(width: 60, height: 60) \(plain(m)) }
                VStack { \(m) HStack { \(m) Rect().fill("#808080").frame(width: 40, height: 40).blend("differenceBlendMode") } }
                VStack { \(m) HStack { \(m) Circle().fill("#000000").frame(width: 14, height: 14).blend("sourceOut") } }
            }.frame(width: 120, height: 120).background("#0000ff")
            """
        }
        let pictures = try assertSameAsTheLongWay("below", document, steps: [0, 1]) { screen, _ in screen.change(0) { $0.set("tint", "#ffff00") } }
        XCTAssertNotEqual(pictures[0], pictures[1])
    }

    func testRowsOfAScrolledListAreCutAsOnTheLongWay() throws {
        func document(_ m: String) -> String {
            """
            state dot = 14
            ZStack(alignment: "topLeading") { \(m)
                ScrollView { \(m)
                    VStack(spacing: 4) { \(m)
                        for row in range(40) key row {
                            HStack(spacing: 4) { \(m)
                                ZStack { \(m) \(Self.box) if row % 3 == 0 { Hole(size: dot) } }
                                \(plain(m))
                            }
                        }
                    }
                }.frame(width: 120, height: 100)
                HStack { \(m) Rect().fill("#808080").frame(width: 120, height: 20).blend("difference") }
            }.frame(width: 120, height: 120).background("#0000ff")
            """
        }
        let pictures = try assertSameAsTheLongWay("scrolled", document, steps: [0, 3, 8, 14]) { screen, step in
            screen.scroll(CGPoint(x: 60, y: 60), dx: 0, dy: -23, precise: true)
            if step == 10 { screen.change(0) { $0.set("dot", 20) } }
        }
        XCTAssertEqual(Set(pictures).count, pictures.count)
    }

    func testCutsInsideClipsMasksAndLayersOfTheirOwnMatchTheLongWay() throws {
        for wrapper in [".cornerRadius(12).clip()", ".mask(\"circle\")", ".blur(2)", ".opacity(0.5)", ".rotation(90)", ".scale(x: 1, y: -1)"] {
            func document(_ m: String) -> String {
                """
                ZStack(alignment: "topLeading") { \(m)
                    VStack(spacing: 2) { \(m)
                        HStack(spacing: 2) { \(m) ZStack { \(m) \(Self.box) Hole(size: 16) } ZStack { \(m) \(Self.box) Rect().fill("#00ff00").frame(width: 8, height: 8).blend("multiply") } }
                        \(plain(m))
                    }.frame(width: 70, height: 50)\(wrapper)
                    \(plain(m))
                }.frame(width: 120, height: 120).background("#0000ff")
                """
            }
            _ = try assertSameAsTheLongWay(wrapper, document)
        }
    }

    func testAHostedViewWithACutMatchesTheLongWay() throws {
        func outer(_ m: String) -> String {
            """
            ZStack(alignment: "topLeading") { \(m)
                VStack(spacing: 2) { \(m) Media("screen:child").frame(width: 100, height: 60) \(plain(m)) }
                HStack { \(m) Rect().fill("#808080").frame(width: 30, height: 30).blend("difference") }
            }.frame(width: 120, height: 120).background("#0000ff")
            """
        }
        func child(_ m: String) -> String {
            "VStack(spacing: 2) { \(m) HStack(spacing: 2) { \(m) ZStack { \(m) \(Self.box) Hole(size: 16) } } \(plain(m)) }"
        }
        let pictures = try assertSameAsTheLongWay("hosted", outer, child: child)
        XCTAssertNotEqual(pictures[0], try shot(outer("").replacingOccurrences(of: "screen:child", with: "screen:none"), child: child("")).picture)
    }
}

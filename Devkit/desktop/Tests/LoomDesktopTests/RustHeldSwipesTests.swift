#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomUI
import LoomWireBytes
import XCTest

final class RustHeldSwipesTests: XCTestCase {
    private typealias Act = (Screen) -> Void
    private let rest: Act = { _ in }
    private let lift: Act = { _ = $0.lift() }
    private let back: Act = { $0.scrollActions.glide($0.runtime.root, by: -$0.runtime.root.scrollPosition, animated: true, in: $0) }
    private let night: Act = { screen in do { screen.wear(try Palette(file: nil, name: "Night")) } catch { XCTFail("\(error)") } }
    private let drag = ".onSwipeDrag(leading: true, trailing: true) { log = log + phase + str(translation) + \",\" }.offset(x: log == \"\" ? 0 : 20)"
    private let view = ".onSwipe { log = log + str(i) + str(direction) + \",\" }"
    private static let options = """
    leading: [["id": "read", "title": "Read", "color": "#3080ff"]],
    trailing: [["id": "pin", "title": "Pin", "color": "#20a060"], ["id": "archive", "title": "Archive", "color": "#e04040"]], trailingInset: 1, surface: "#dddddd"
    """

    private func wheel(_ y: Double, _ dx: Double, _ dy: Double = 0) -> Act { { _ = $0.scroll(CGPoint(x: 150, y: y), dx: dx, dy: dy, precise: true) } }
    private func side(_ y: Double, _ dx: Double, _ count: Int = 8) -> [Act] { Array(repeating: wheel(y, dx), count: count) }
    private func press(_ x: Double, _ y: Double) -> Act { { $0.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) } }
    private func move(_ x: Double, _ y: Double) -> Act { { $0.move(CGPoint(x: x, y: y), held: true) } }
    private func release(_ x: Double, _ y: Double) -> Act { { $0.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) } }
    private func rests(_ count: Int) -> [Act] { Array(repeating: rest, count: count) }

    private func rows(_ modifier: String = ".reveal(\(options)) { log = log + str(i) + action + \",\" }", rows: String = "LazyVStack(spacing: 0)", key: String = "i", footer: String = "") -> String {
        """
        import scroll
        state rows = []
        state log = ""
        state pinned = false
        ScrollView { \(rows) { for i in rows key \(key) {
            Text("Row \\(i)").frame(width: 300, height: 50).background(i % 2 == 0 ? "#ffffff" : "#eef2ff").id("row" + str(i)).onTap { log = log + "tap" + str(i) + "," }\(modifier)
        } } \(footer) }.frame(width: 300, height: 300)
        """
    }

    private struct Recording: Decodable {
        struct Frame: Decodable { let log: String?, places: String, image: Int }
        let images: [Data], cases: [String: [Frame]], wheels: [[Double]], icons: [[String]]
    }
    private static let swift = Result {
        #if os(Windows)
        let (name, size) = ("RustHeldSwipes.windows", 2924254)
        #else
        let (name, size) = ("RustHeldSwipes", 3151432)
        #endif
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("CheckScreens/\(name).json.zst")
        let bytes = try XCTUnwrap(LoomZstandard.frames(Array(Data(contentsOf: file))[...], expected: size))
        return try JSONDecoder().decode(Recording.self, from: Data(bytes))
    }
    private var reference = 0

    private func compare(_ source: String, _ acts: [Act], pictures: [Int], drawn: Int? = nil, scales: [Double] = [1], directions: [Bool] = [false], prepare: @escaping (Screen) -> Void = { _ in }, line: UInt = #line) throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        hold(Screen.reportsLift, true) { Screen.reportsLift = $0 }
        let size = CGSize(width: 300, height: 300), swift = try Self.swift.get()
        for (scale, rightToLeft) in scales.flatMap({ scale in directions.map { (scale, $0) } }) {
            for steps in pictures + [acts.count] {
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": .list((0 ..< 40).map(Value.int))], rightToLeft: rightToLeft)
                prepare(screen)
                var places: [String] = [], held = 0
                let picture = try film(screen, size, scale, steps: steps) { step in
                    held += screen.drawsRustPage ? 1 : 0
                    acts[step](screen)
                    places.append(screen.swipedRow.map { "\($0.id) \($0.isOpen) \($0.isTracked)" } ?? "none")
                }
                if drawn == nil || steps == acts.count { XCTAssertGreaterThanOrEqual(held, drawn ?? steps, line: line) }
                let frame = try XCTUnwrap(swift.cases[name]?.dropFirst(reference).first, line: line)
                reference += 1
                let detail = "\(steps) at \(scale), right to left \(rightToLeft)"
                XCTAssertEqual(screen.runtime.value(of: "log"), frame.log.map(Value.string), detail, line: line)
                XCTAssertEqual(places.joined(separator: "|"), frame.places, detail, line: line)
                XCTAssertEqual(picture, swift.images[frame.image], detail, line: line)
            }
        }
    }

    func testARowOpensSettlesAndClosesInRustAsInSwift() throws {
        for list in ["LazyVStack(spacing: 0)", "VStack(spacing: 0)"] {
            let acts = side(75, -14) + [lift] + rests(30) + side(125, 9, 5) + [lift] + rests(6) + [wheel(125, 0, -8)] + rests(30) + [wheel(125, 0, -200), rest]
            try compare(rows(rows: list), acts, pictures: [4, 8, 12, 38, 42, 46, 56, 80], scales: [1, 1.25, 2], directions: [false, true])
        }
    }

    func testRowsThatComeAndGoAreHeardBesideSwipesInRustAsInSwift() throws {
        let heard = ".onAppear { log = log + \"a\" + str(i) }.onDisappear { log = log + \"d\" + str(i) }"
        let acts = side(75, -14) + [lift] + rests(30) + [press(270, 75), release(270, 75)] + rests(30) + [wheel(125, 0, -200), wheel(125, 0, -170), rest] + side(125, 9, 5) + [lift] + rests(6) + [wheel(125, 0, 90)] + rests(4)
        for modifier in [drag, view, ".reveal(\(Self.options)) { log = log + str(i) + action }"] {
            try compare(rows(modifier + heard), acts, pictures: [4, 8, 12, 38, 42, 46, 74, 78, 84])
        }
    }

    func testAPressOnAButtonAnswersOnceForTheRightRow() throws {
        let open = side(75, -14) + [lift] + rests(30)
        try compare(rows(), open + [press(270, 75), rest, move(100, 75), rest, move(270, 75), rest, release(270, 75)] + rests(30) + [press(270, 75), release(270, 75), rest], pictures: [40, 42, 44, 46, 50], directions: [false, true])
        try compare(rows(), open + [press(270, 75), move(100, 75), release(100, 75)] + rests(4) + [press(270, 75), release(270, 75)] + rests(20), pictures: [42, 46, 52])
        hold(Screen.rustKeys, true) { Screen.rustKeys = $0 }
        let withField = rows(footer: #"TextField("Note", text: $log).frame(width: 300, height: 36)"#)
        try compare(withField, open + [press(270, 75), release(270, 75)] + rests(30), pictures: [40, 42])
    }

    func testAPressElsewhereClosesTheRowAndIsStillATap() throws {
        let open = side(75, -14) + [lift] + rests(30)
        try compare(rows(), open + [press(150, 225), rest, release(150, 225)] + rests(30), pictures: [40, 41, 45])
        try compare(rows(), open + [press(40, 75), rest, release(40, 75)] + rests(30) + [press(40, 75), release(40, 75), rest], pictures: [40, 41, 45])
        try compare(rows(), side(75, -14, 5) + [press(150, 225), release(150, 225), wheel(75, -14), rest, lift] + rests(30), pictures: [6, 8, 12])
    }

    func testAFullSwipeAnswersOnceAlsoAfterRowsMoved() throws {
        let insert: Act = { $0.runtime.set("rows", .list((-3 ..< 40).map(Value.int))) }
        try compare(rows(), side(75, -30, 10) + [lift] + rests(40), pictures: [6, 10, 12, 20], scales: [1, 2], directions: [false, true])
        try compare(rows(), side(75, -30, 5) + [insert] + side(75, -30, 5) + [lift] + rests(40), pictures: [6, 8, 12])
        try compare(rows(), side(75, -14) + [lift] + rests(30) + [insert, rest, press(270, 225), release(270, 225)] + rests(30), pictures: [40, 42, 44])
    }

    func testButtonsThatFillOrWaitForAChangeAnswerInRustAsInSwift() throws {
        let fill = ".reveal(trailing: [[\"id\": \"gone\", \"title\": \"Delete\", \"destructive\": true, \"fill\": true]]) { log = log + str(i) + action }"
        try compare(rows(fill), side(75, -30, 10) + [lift] + rests(90), pictures: [14, 20, 30, 36, 60])
        let waits = ".reveal(trailing: [[\"id\": pinned ? \"unpin\" : \"pin\", \"title\": pinned ? \"Unpin\" : \"Pin\", \"animationGroup\": \"pin\", \"closeOnUpdate\": true]]) { log = log + str(i) + action }"
        let open = side(75, -14) + [lift] + rests(30), change: Act = { $0.runtime.set("pinned", .bool(true)) }
        try compare(rows(waits), open + [press(270, 75), release(270, 75)] + rests(5) + [change] + rests(30), pictures: [44, 48, 54])
        try compare(rows(waits), open + [press(270, 75), release(270, 75)] + rests(60), pictures: [50, 72, 80])
    }

    func testDraggedRowsAndSwipedViewsAnswerInRustAsInSwift() throws {
        try compare(rows(drag), side(75, -14) + [lift] + rests(4) + side(125, 12, 4) + [press(150, 225), release(150, 225), lift, rest], pictures: [4, 9], directions: [false, true])
        try compare(rows(view), side(75, -14) + [lift] + rests(4) + side(125, 14) + [lift] + side(125, 4, 3) + [lift, rest], pictures: [9], directions: [false, true])
        for alone in [drag, view] {
            try compare("state log = \"\"\nlet i = 7\nText(log).frame(width: 300, height: 300).background(\"#eef2ff\")" + alone, side(75, -14) + [lift, rest], pictures: [4])
        }
    }

    func testKeysPressTheOutermostViewInRustAsInSwift() throws {
        hold(Screen.rustKeys, true) { Screen.rustKeys = $0 }
        let field = "state log = \"\"\nVStack { TextField(\"Note\", text: $log).frame(width: 200, height: 36) }.frame(width: 300, height: 300).onTap { log = log + \"tap,\" }"
        try compare(field, [press(150, 150), release(150, 150)] + ["tab", "space", "enter"].map { name in { $0.key(name, modifiers: 0) } } + [rest], pictures: [])
    }

    func testAnOpenRowGoesToSwiftAndBackWithItsPlaceAndSpeed() throws {
        let back = [self.back, rest, rest, rest]
        try compare(rows(), side(75, -14, 5) + back + side(75, -14, 4) + [lift] + rests(30), pictures: [6, 8, 12, 16], drawn: 5)
        try compare(rows(), side(75, -14) + [lift, rest, rest] + back + rests(30) + [press(270, 75), release(270, 75)] + rests(30), pictures: [12, 14, 18, 30, 50], drawn: 20)
        try compare(rows(), side(75, -14) + [lift] + rests(30) + back + [press(270, 75), release(270, 75)] + rests(30), pictures: [41, 44, 48], drawn: 30)
    }

    func testASwipeThatEscapeOrTheHostEndsAnswersInRustAsInSwift() throws {
        let ends: [Act] = [{ $0.key("escape", modifiers: 0) }, { $0.closeSwipedRow() }]
        for modifier in [drag, view, ".reveal(\(Self.options)) { log = log + str(i) + action }"] {
            for end in ends {
                try compare(rows(modifier), side(75, -14) + [end] + side(75, -14, 4) + [lift] + rests(30) + side(125, -14) + [lift, rest], pictures: [8, 9, 11, 14, 20])
            }
        }
    }

    func testASwipeGoesOnWhenThePageTakesAnotherTheme() throws {
        for modifier in [drag, view, ".reveal(\(Self.options)) { log = log + str(i) + action }"] {
            try compare(rows(modifier), side(75, -14, 5) + [night] + side(75, -14, 5) + [lift] + rests(30) + side(125, -14) + [lift, rest], pictures: [5, 6, 8, 12, 30], drawn: 30)
        }
    }

    func testTheHostRefusesSwipesAndHearsTheirWheelInRustAsInSwift() throws {
        var heard: [Double] = []
        try compare(rows(), side(75, -14) + [lift] + rests(30) + side(125, 14) + [lift] + rests(10), pictures: [8, 44], prepare: { $0.allowsSwipe = { $0 < 0 } })
        try compare(rows(), side(75, -14) + [lift] + rests(30) + [{ $0.closeSwipedRow() }] + rests(20), pictures: [41, 45], prepare: { screen in
            heard.append(0)
            screen.claimedWheel = { heard.append($1.dx) }
        })
        let turns = heard.split(separator: 0).map(Array.init)
        XCTAssertEqual(turns, try Self.swift.get().wheels)
        XCTAssertTrue(turns.allSatisfy { $0 == turns[0] && $0.count == 8 })
    }

    func testMovingIconsOfTheHostAreDrawnAndPlayedInRustAsInSwift() throws {
        var played: [[String]] = []
        func pixels(_ shade: UInt8) throws -> LoomPixelImage {
            try XCTUnwrap(LoomPixelImage(width: 20, height: 20, bytesPerRow: 80, pixels: (0 ..< 400).flatMap { $0 < 160 ? [shade, 128, 50, 255] : [0, 0, 0, 0] as [UInt8] }))
        }
        let still = try pixels(20), moving = try pixels(220)
        let dress: (Screen) -> Void = { screen in
            played.append([])
            screen.makeSwipeIcon = { action, _, _, _ in
                guard action != "read" else { return nil }
                let layer = SimpleLayer()
                layer.contents = still
                return LoomRevealIcon(layer: layer, size: CGSize(width: 20, height: 20), verticalOffset: 1) {
                    played[played.count - 1].append("\(action) \($0)")
                    layer.contents = $0 ? moving : still
                }
            }
        }
        let open = side(75, -14) + [lift] + rests(30)
        try compare(rows(), open + [press(270, 75), rest, release(270, 75)] + rests(20) + side(125, 14) + [lift] + rests(10), pictures: [1, 3, 6, 9, 12, 41, 45, 66, 70], scales: [1, 2], directions: [false, true], prepare: dress)
        try compare(rows(), side(75, -30, 10) + [lift] + rests(20), pictures: [8, 14], prepare: dress)
        let changes = ".reveal(trailing: [[\"id\": pinned ? \"unpin\" : \"pin\", \"title\": \"Pin\", \"animationGroup\": \"pin\"]]) { log = log + str(i) + action }"
        try compare(rows(changes), open + [{ $0.runtime.set("pinned", .bool(true)) }] + rests(10) + [press(270, 75), release(270, 75), rest], pictures: [40, 41, 44], prepare: dress)
        XCTAssertEqual(played, try Self.swift.get().icons)
        XCTAssertTrue(played.contains { $0.contains("pin true") })
    }
}
#endif

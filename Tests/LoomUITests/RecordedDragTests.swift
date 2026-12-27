#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RecordedDragTests: RecordedEventsTestCase {
    private let rowColors: [(name: String, color: UInt32, height: Int)] = [("red", 0xFF0000, 40), ("green", 0x00AA00, 50), ("blue", 0x0000FF, 40), ("orange", 0xFFAA00, 50), ("cyan", 0x00AAFF, 40), ("violet", 0xAA00FF, 50)]

    private func rows(in stack: String, height: CGFloat = 320) -> Page {
        let rows = rowColors.map { Value.record(["id": .string($0.name), "color": .string(String(format: "#%06x", $0.color)), "height": .int($0.height)]) }
        let source = """
        state rows = []
        ScrollView { \(stack)(spacing: 4) { for row in rows key row.id { Rect().fill(row.color).frame(height: row.height).fillWidth() }.onMove { emit("move", from, to) } } }.background("#ffffff")
        """
        return Page(source: source, size: CGSize(width: 240, height: height), state: ["rows": .list(rows)], colors: Dictionary(uniqueKeysWithValues: rowColors.map { ($0.name, $0.color) })) { view, name, arguments in
            guard name == "move", case var .list(rows)? = view.runtime.value(of: "rows"), let from = arguments.first?.asInt, let to = arguments.last?.asInt else { return }
            rows.insert(rows.remove(at: from), at: to)
            view.runtime.set("rows", .list(rows))
        }
    }

    private let noRoom = "On a Rust page the other rows make no room for a dragged row, and it is still seen at its old place (#4622)"
    private let pastTwoRows = """
    0.000 move 200 20
    0.050 down 200 20
    0.120 drag 200 23
    0.140 drag 200 31
    0.160 drag 200 46
    0.180 drag 200 66
    0.200 drag 201 84
    0.260 drag 201 97
    0.340 drag 202 112
    0.500 drag 202 120
    0.900 drag 202 121
    1.300 up 202 121
    """

    func testARowDraggedPastTwoRowsAndDropped() throws {
        let known = ["6 drag: green, red", "7 drag: green, red", "8 drag: green, red", "9 drag: blue, green, red", "10 drag: blue, green, red", "11 drag: blue, green, red", "12 up: blue, green, red"]
        for stack in ["VStack", "List"] { try compare(pastTwoRows, on: rows(in: stack), recording: "rows-past-two-\(stack)", known: known, because: noRoom) }
    }

    func testARowDraggedAwayAndBackToItsPlace() throws {
        let tape = """
        0.000 down 120 200
        0.060 drag 120 190
        0.080 drag 120 160
        0.100 drag 121 130
        0.300 drag 121 110
        0.700 drag 121 140
        0.720 drag 121 170
        0.740 drag 120 196
        1.100 drag 120 200
        1.500 up 120 200
        """
        let known = ["3 drag: cyan, orange", "4 drag: blue, cyan, orange", "5 drag: blue, cyan, orange", "6 drag: blue, cyan, orange", "7 drag: blue, cyan, orange", "8 drag: cyan"]
        for stack in ["VStack", "List"] { try compare(tape, on: rows(in: stack), recording: "rows-and-back-\(stack)", known: known, because: noRoom) }
    }

    func testARowDraggedInAScrolledList() throws {
        try compare("""
        0.000 move 236 40
        0.200 down 236 40
        0.300 drag 236 60
        0.400 drag 236 70
        0.500 up 236 70
        1.400 down 120 60
        1.500 drag 120 66
        1.600 drag 120 84
        1.800 drag 121 110
        2.400 drag 121 112
        2.800 up 121 112
        """, on: rows(in: "List", height: 180), recording: "rows-scrolled", settles: true, known: ["10 drag: blue, orange"], because: noRoom)
    }

    func testAPressThatEndsBeforeADragMovesNothing() throws {
        let page = rows(in: "List"), tape = try RecordedEvent.tape("0.000 down 200 20\n0.050 drag 200 21\n0.100 up 200 21")
        for isRust in [false, true] {
            let moments = try play(tape, on: page, isRust: isRust)
            XCTAssertEqual(moments.last?.places, moments.first?.places)
            XCTAssertEqual(moments.last?.state, moments.first?.state)
            XCTAssertEqual(moments.last?.calls, [])
        }
    }

    private func slider(_ style: String) -> Page {
        let source = """
        state level = 0.25
        ZStack { Slider(level\(style).tint("#ff0000").background("#00aa00").onChange { level = newValue; emit("level", newValue) }.frame(width: 200, height: 30) }.fillWidth().fillHeight().background("#ffffff")
        """
        return Page(source: source, size: CGSize(width: 240, height: 80), colors: ["fill": 0xFF0000, "track": 0x00AA00])
    }

    func testASliderDraggedToBothSides() throws {
        let tape = """
        0.000 move 70 40
        0.050 down 70 40
        0.100 drag 74 40
        0.120 drag 96 41
        0.140 drag 140 43
        0.200 drag 188 44
        0.300 drag 230 44
        0.500 drag 150 60
        0.540 drag 60 70
        0.700 drag 5 70
        0.900 drag 101 45
        1.200 up 101 45
        """
        try compare(tape, on: slider(")"), recording: "slider")
        let known = ["3 drag: fill, track", "4 drag: fill, track", "5 drag: fill, track", "6 drag: fill, track", "7 drag: fill, track", "8 drag: fill, track", "9 drag: fill, track", "10 drag: fill, track", "11 drag: fill, track"]
        try compare(tape, on: slider(", lineWidth: 8).linear([\"live\": false])"), recording: "slider-at-the-end", known: known, because: "On a Rust page a bar that reports only the end of a drag stands still until then (#4622)")
    }

    private func swipeRow() -> Page {
        let source = """
        ScrollView { VStack(spacing: 0) {
            Rect().fill("#00aaff").frame(height: 60).fillWidth().reveal(leading: [["id": "read", "title": "Read", "color": "#aa00ff"]], trailing: [["id": "pin", "title": "Pin", "color": "#00aa00"], ["id": "delete", "title": "Delete", "color": "#ff0000", "destructive": true]]) { emit("reveal", action) }
            Rect().fill("#ffaa00").frame(height: 60).fillWidth()
        } }.background("#ffffff")
        """
        return Page(source: source, size: CGSize(width: 300, height: 160), colors: ["row": 0x00AAFF, "read": 0xAA00FF, "pin": 0x00AA00, "delete": 0xFF0000, "next": 0xFFAA00])
    }

    func testARowSwipedOpenAndClosed() throws {
        try compare("""
        0.000 touch 200 30 0 0
        0.016 swipe 200 30 -8 0
        0.032 swipe 200 30 -24 0
        0.048 swipe 200 30 -40 1
        0.200 swipe 200 30 -30 0
        0.400 swipe 200 30 -6 0
        0.600 lift 200 30 0 0
        1.400 touch 120 30 0 0
        1.416 swipe 120 30 20 0
        1.432 swipe 120 30 50 0
        1.448 swipe 120 30 60 0
        1.464 lift 120 30 0 0
        """, on: swipeRow(), recording: "swipe", settles: true)
    }

    private func longList() -> Page {
        let source = """
        ScrollView { VStack(spacing: 0) { for color in ["#ff0000", "#00aa00", "#0000ff"] key color { Rect().fill(color).frame(height: 300).fillWidth() } } }.background("#ffffff")
        """
        return Page(source: source, size: CGSize(width: 240, height: 300), colors: ["first": 0xFF0000, "second": 0x00AA00, "third": 0x0000FF])
    }

    func testTheScrollBarDraggedDownAndBack() throws {
        try compare("""
        0.000 move 236 40
        0.100 down 236 40
        0.160 drag 236 44
        0.180 drag 236 60
        0.200 drag 235 100
        0.300 drag 235 160
        0.500 drag 230 290
        0.700 drag 230 120
        0.900 drag 231 90
        1.200 up 231 90
        """, on: longList(), recording: "scroll-bar")
    }

    func testAPressBesideTheScrollBarMovesAPage() throws {
        try compare("""
        0.000 move 236 40
        0.300 down 236 250
        0.400 up 236 250
        1.400 down 236 20
        1.500 up 236 20
        """, on: longList(), recording: "scroll-bar-page", settles: true)
    }

    func testAStepSliderDraggedToItsLastStep() throws {
        let source = """
        state step = 0
        ZStack { StepSlider(value: step, steps: ["A", "B", "C"]).tint("#ff0000").padding(h: 14, v: 12).frame(width: 200).onChange { step = newValue; emit("step", newValue) } }.fillWidth().fillHeight().background("#ffffff")
        """
        let known = ["3 drag: fill", "4 drag: fill", "5 drag: fill", "6 drag: fill"]
        try compare("""
        0.000 down 32 40
        0.050 drag 40 40
        0.080 drag 80 41
        0.120 drag 125 42
        0.300 drag 160 42
        0.360 drag 205 42
        0.700 up 205 42
        """, on: Page(source: source, size: CGSize(width: 240, height: 80), colors: ["fill": 0xFF0000]), recording: "step-slider", settles: true, known: known, because: "On a Rust page a step slider stands still until the release (#4622)")
    }

    func testASwitchDraggedOn() throws {
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { throw XCTSkip("A pressed switch is not lifted when the system reduces motion") }
        let source = """
        state on = false
        ZStack { Toggle(isOn: $on).tint("#ff0000").onChange { emit("on", on) } }.fillWidth().fillHeight().background("#0000ff")
        """
        let known = ["1 down: knob", "2 drag: knob", "3 drag: knob, track", "4 drag: knob, track"]
        try compare("""
        0.000 down 112 40
        0.200 drag 115 40
        0.250 drag 121 40
        0.300 drag 128 40
        0.600 up 128 40
        """, on: Page(source: source, size: CGSize(width: 240, height: 80), colors: ["track": 0xFF0000, "knob": 0xFFFFFF]), recording: "switch", settles: true, known: known, because: "On a Rust page the knob of a switch is not lifted and does not follow the drag (#4622)")
    }
}
#endif

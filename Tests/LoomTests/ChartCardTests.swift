import LoomCompiler
@testable import LoomCore
import XCTest

final class ChartCardTests: XCTestCase {
    private final class Shown: ChartDisplaying, ChartPreviewDisplaying {
        let name: String
        let log: (String) -> Void
        var isPieZoomed = false

        init(_ name: String, log: @escaping (String) -> Void) { (self.name, self.log) = (name, log) }

        func showPie(_ zoom: ChartPieZoom?) { log("\(name) pie \(zoom.map { "\($0.data.count)" } ?? "closed")") }
        func applyInteractiveRange(_ range: ClosedRange<Double>, dragging: Bool) { log("\(name) \(range)\(dragging ? " dragging" : "")") }
        func applyInteractiveVisible(_ ids: [String]) { log("\(name) \(ids.joined(separator: " "))") }
    }

    private final class Sink: LoomRuntimeDelegate {
        let log: (String) -> Void

        init(log: @escaping (String) -> Void) { self.log = log }

        func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) { log(([name] + args.map(\.text)).joined(separator: " ")) }
        func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) {}
        func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession) {}
    }

    private var runtime: LoomRustSession!
    private var sink: Sink!
    private var log: [String] = []
    private var shown: [ObjectIdentifier: Shown] = [:]

    private func open(_ body: String) throws {
        runtime = LoomRustSession(document: try LoomCompiler.compile("""
        state days = [1, 2, 3]
        state lines = [["id": "a", "name": "Joined", "values": [1, 2, 3]], ["id": "b", "name": "Left", "values": [3, 2, 1]]]
        state range = [0, 1]
        state other = [0, 1]
        state visible = ["a", "b"]
        \(body)
        """))
        log = []
        shown = [:]
        sink = Sink { [weak self] in self?.log.append($0) }
        runtime.delegate = sink
    }

    private func all(_ kind: NodeKind, in element: Element? = nil) -> [Element] {
        let element: Element = element ?? runtime.root
        return (element.kind == kind ? [element] : []) + element.children.flatMap { all(kind, in: $0) }
    }

    private func part(_ element: Element, _ name: String) -> Shown {
        let id = ObjectIdentifier(element)
        let known = shown[id] ?? Shown(name) { [weak self] in self?.log.append($0) }
        shown[id] = known
        return known
    }

    private func card(_ element: Element) -> ChartCard<Shown, Shown> {
        ChartCard(around: element, chart: { self.part($0, "chart") }, preview: { self.part($0, "strip") })
    }

    private let whole = """
    VStack {
        Chart(type: .percent, series: lines, x: days, zoomToPie: true).onZoom { emit("zoom", x, index) }.onZoomOut { emit("out") }
        ChartPreview(type: .percent, series: lines, x: days).onChange { emit("range", newValue) }
        ChartLegend(series: lines).onChange { emit("visible", newValue) }
    }
    """

    func testPartsAreFoundThroughGroupsAndTheFirstOfAKindCounts() {
        func node(_ kind: NodeKind) -> Element { Element(node: 0, kind: kind) }
        let parent = node(.vstack), group = node(.group), chart = node(.chart), preview = node(.chartPreview), legend = node(.chartLegend)
        let boxed = node(.vstack), hidden = node(.chart)
        boxed.children = [hidden]
        parent.children = [boxed, group, node(.chart), legend, node(.chartPreview)]
        group.parent = parent
        legend.parent = parent
        group.children = [chart, preview]
        preview.parent = group
        for element in [preview, legend] {
            let found = card(element)
            XCTAssertTrue(found.chart != nil && found.chart === shown[ObjectIdentifier(chart)])
            XCTAssertTrue(found.preview != nil && found.preview === shown[ObjectIdentifier(preview)])
            XCTAssertNil(shown[ObjectIdentifier(hidden)])
        }
        XCTAssertNil(card(parent).chart)
        XCTAssertNil(card(parent).preview)
    }

    func testAChartWithoutAPictureIsPassedOver() throws {
        try open("VStack { Chart(type: .line, series: lines, x: days, range: $other)\n Chart(type: .line, series: lines, x: days, range: $range)\n ChartPreview(type: .line, series: lines, x: days, range: $range) }")
        let strip = try XCTUnwrap(all(.chartPreview).first), first = try XCTUnwrap(all(.chart).first)
        let card = ChartCard<Shown, Shown>(around: strip, chart: { $0 === first ? nil : self.part($0, "chart") }, preview: { _ in nil })
        card.choose(0...0.5, in: strip, on: nil, dragging: false, runtime: runtime)
        XCTAssertEqual(log, ["chart 0.0...0.5"])
        XCTAssertNil(card.preview)
    }

    func testAClickOpensAndClosesThePieOnTheChartAndItsStrip() throws {
        try open(whole)
        let element = try XCTUnwrap(all(.chart).first), other = Shown("second") { self.log.append($0) }
        let zoom = ChartPieZoom(data: ChartData(x: [1, 2, 3], series: []), range: 0...1)
        card(element).show(.openPie(zoom), on: other)
        card(element).show(.closePie, on: part(element, "chart"))
        XCTAssertEqual(log, ["second pie 3", "strip pie 3", "chart pie closed", "strip pie closed"])
        log = []
        for click in [ChartClick.none, .zoomOut, .zoom(x: 2, index: 1)] { card(element).show(click, on: other) }
        XCTAssertEqual(log, [])
    }

    func testTheDocumentHearsOnlyOfZooms() throws {
        try open(whole)
        let element = try XCTUnwrap(all(.chart).first)
        for click in [ChartClick.none, .closePie, .openPie(ChartPieZoom(data: .empty, range: 0...1))] { runtime.performChartClick(click, on: element) }
        XCTAssertEqual(log, [])
        runtime.performChartClick(.zoom(x: 2, index: 1), on: element)
        runtime.performChartClick(.zoomOut, on: element)
        XCTAssertEqual(log, ["zoom 2 1", "out"])
    }

    func testARangeMovesTheChartAndThenReachesTheDocument() throws {
        try open(whole)
        let element = try XCTUnwrap(all(.chartPreview).first), strip = part(element, "strip")
        card(element).choose(0...0.5, in: element, on: strip, dragging: true, runtime: runtime)
        XCTAssertEqual(log, ["chart 0.0...0.5 dragging", "range [0, 0.5]"])
    }

    func testADayOfThePieStaysOnTheCard() throws {
        try open(whole)
        let element = try XCTUnwrap(all(.chartPreview).first), strip = part(element, "strip")
        strip.isPieZoomed = true
        card(element).choose(0...0.5, in: element, on: strip, dragging: true, runtime: runtime)
        XCTAssertEqual(log, ["chart 0.0...0.5"])
        strip.isPieZoomed = false
        log = []
        let second = Shown("second") { self.log.append($0) }
        second.isPieZoomed = true
        card(element).choose(0...0.5, in: element, on: second, dragging: false, runtime: runtime)
        XCTAssertEqual(log, ["chart 0.0...0.5"], "the strip that was dragged counts")
    }

    func testAChartWithARangeOfItsOwnWaitsForTheDocument() throws {
        try open("VStack { Chart(type: .line, series: lines, x: days, range: $other)\n ChartPreview(type: .line, series: lines, x: days, range: $range) }")
        let element = try XCTUnwrap(all(.chartPreview).first)
        card(element).choose(0...0.5, in: element, on: part(element, "strip"), dragging: false, runtime: runtime)
        XCTAssertEqual(log, [])
        XCTAssertEqual(runtime.value(of: "range"), .list([.double(0), .double(0.5)]))
    }

    func testChosenSeriesReachTheDocumentAndThenTheCard() throws {
        try open(whole)
        let element = try XCTUnwrap(all(.chartLegend).first)
        card(element).choose(["b"], in: element, runtime: runtime)
        XCTAssertEqual(log, ["visible [b]", "chart b", "strip b"])
        try open("VStack { Chart(type: .line, series: lines, x: days)\n ChartLegend(series: lines, visible: $visible) }")
        let bound = try XCTUnwrap(all(.chartLegend).first)
        card(bound).choose(["b"], in: bound, runtime: runtime)
        XCTAssertEqual(log, [])
        XCTAssertEqual(runtime.value(of: "visible"), .list([.string("b")]))
    }
}

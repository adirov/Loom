import Foundation
import LoomCompiler
@_spi(LoomTools) @testable import LoomCore
@_spi(LoomDesktop) @testable import LoomTools
import XCTest

final class ProfilePortableTests: XCTestCase {
    private func phase(_ name: String, instructions: UInt64?, memory: Int = 1024) -> LoomProfileReport.Phase {
        .init(name: name, instructions: instructions, milliseconds: 1.25, memoryDeltaBytes: memory,
              layers: 3, flatLayers: 1, evaluations: 5, renderPasses: 1,
              elementEvaluations: ["item": 5], dirtyCauses: ["layout": 1], renderCauses: ["layout": 1], scrollDistance: 0)
    }

    func testSummaryAndJSONKeepPhaseFieldsAndCounterReason() throws {
        let report = LoomProfileReport(scenario: "default", instrumentationAvailable: false, updateSlots: ["visible"],
            phases: [phase("open", instructions: 5000), phase("update", instructions: nil, memory: -2048)])
        XCTAssertEqual(report.summary(top: 3, unavailableReason: "not supported"), """
        open  5000 instructions  1.25 ms  3 layers (1 flat)  5 evaluations  +1 KiB
        update  n/a instructions  1.25 ms  3 layers (1 flat)  5 evaluations  -2 KiB
        instructions n/a: not supported
        """)
        XCTAssertTrue(report.summary(top: 3, unavailableReason: nil).hasSuffix("instructions n/a: the counter read failed"))
        let available = LoomProfileReport(scenario: "default", instrumentationAvailable: true, updateSlots: [], phases: [phase("open", instructions: 1)])
        XCTAssertFalse(available.summary(top: 3, unavailableReason: "not supported").contains("not supported"))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(report)) as? [String: Any])
        XCTAssertEqual(object["scenario"] as? String, "default")
        XCTAssertEqual(object["instrumentationAvailable"] as? Bool, false)
        XCTAssertEqual(object["updateSlots"] as? [String], ["visible"])
        let phases = try XCTUnwrap(object["phases"] as? [[String: Any]])
        XCTAssertEqual(phases[0]["instructions"] as? Int, 5000)
        XCTAssertNil(phases[1]["instructions"])
        XCTAssertEqual(phases[1]["memoryDeltaBytes"] as? Int, -2048)
        XCTAssertEqual(phases[0]["elementEvaluations"] as? [String: Int], ["item": 5])
    }

    func testSummaryIncludesRealProfilerReportAndOnlyFirstEightFaults() throws {
        let document = try LoomCompiler.compile("""
        state n = 6
        state xs = [1, 2, 3]
        func fact(k) = k <= 1 ? 1 : k * fact(k - 1)
        func doubled(list) = map(list, x => fact(x) * 2)
        VStack {
            Text("v \\(fact(n))")
            Text("\\(doubled(xs))")
        }
        """, sourceID: "example.loom")
        let profiler = LoomProfiler()
        let page = LoomTestPage(document: document)
        for node in document.nodes {
            if case let .expr(expr)? = node.prop(.text) { _ = profiler.probe.evaluate(try XCTUnwrap(page.pageSession), expr, []) }
        }
        let functions = profiler.report(document, label: "open")
        XCTAssertTrue(functions.rows.contains { $0.name == "fact" })
        let faults = (0..<9).map { LoomRuntimeFault(message: "fault-\($0)\ncontinuation", frames: []) }
        let report = LoomProfileReport(scenario: "default", instrumentationAvailable: true, updateSlots: [],
            phases: [phase("open", instructions: 1)], functions: [functions], faults: faults)
        let summary = report.summary(top: 1, unavailableReason: nil)
        XCTAssertTrue(summary.contains(functions.text(top: 1)))
        XCTAssertTrue(summary.contains("\nruntime errors:\n  fault-0\n  continuation"))
        XCTAssertTrue(summary.contains("fault-7"))
        XCTAssertFalse(summary.contains("fault-8"))
        let encoded = try JSONEncoder().encode(LoomLiveProfile(report: functions, faults: faults))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        XCTAssertNotNil(object["report"])
        XCTAssertEqual((object["faults"] as? [[String: Any]])?.count, 9)
    }

    func testDiagnosticAggregationAndResetUseActualCallbacks() {
        let trace = ProfileTrace()
        trace.diagnostics.onEvaluation?("item", 2)
        trace.diagnostics.onEvaluation?("item", 3)
        trace.diagnostics.onDirty?("item", [.paint, .layout, .moved])
        trace.diagnostics.onDirty?("other", [.layout, .children])
        trace.diagnostics.onRender?("layout")
        trace.diagnostics.onRender?("layout")
        trace.diagnostics.onRender?("paint")
        XCTAssertEqual(trace.elements, ["item": 5])
        XCTAssertEqual(trace.dirty, ["paint": 1, "layout": 2, "children": 1, "moved": 1])
        XCTAssertEqual(trace.renders, ["layout": 2, "paint": 1])
        trace.reset()
        XCTAssertTrue(trace.elements.isEmpty)
        XCTAssertTrue(trace.dirty.isEmpty)
        XCTAssertTrue(trace.renders.isEmpty)
        trace.diagnostics.onEvaluation?("after", 1)
        XCTAssertEqual(trace.elements, ["after": 1])
    }

    func testFallbackUpdateSkipsProtectedAndUnsupportedSlots() throws {
        let document = try LoomCompiler.compile("""
        state secret = "test-only"
        state unused = []
        state flag = false
        state later = "text"
        VStack {
            TextField("Password", text: $secret).secure()
            Text(later)
        }
        """)
        XCTAssertTrue(document.secretSlots.contains(0))
        XCTAssertEqual(LoomProfileUpdate.values(document, proposed: [:], state: ["flag": .bool(true)]), ["flag": .bool(false)])
        XCTAssertEqual(LoomProfileUpdate.values(document, proposed: ["later": .string("provided")], state: [:]), ["later": .string("provided")])
        let numbers = Document(state: [.init(name: "large", initial: .int(Int.max)), .init(name: "next", initial: .int(6))])
        XCTAssertEqual(LoomProfileUpdate.values(numbers, proposed: [:], state: [:]), ["next": .int(7)])
        let text = Document(state: [.init(name: "word", initial: .string("default"))])
        XCTAssertEqual(LoomProfileUpdate.values(text, proposed: [:], state: ["word": .string("override")]), ["word": .string("override …")])
        XCTAssertEqual(LoomProfileUpdate.values(Document(), proposed: [:], state: [:]), [:])
    }

    func testMeasureProfileRunsOpenUpdateAndScrollIgnoringInactiveBranches() throws {
        let document = try LoomCompiler.compile(#"""
        state count = 0
        state showAlt = false
        func step(n) = n + 1
        VStack {
            if showAlt {
                ScrollView {
                    VStack { for i in range(0, 20) key i { Text("Alt \(i)").frame(height: 30) } }
                }.frame(height: 80).id("alt")
            } else {
                Text("Count \(step(count))").id("label")
                ScrollView {
                    VStack { for i in range(0, 20) key i { Text("Row \(i)").frame(height: 30) } }
                }.frame(height: 80).id("feed")
            }
        }
        """#)
        var counter: UInt64 = 100
        var lastProfiled: StubTestScreen?
        let hooks = LoomProfileHooks<StubTestScreen>(
            make: { diagnostics, profiler in
                let screen = try StubTestScreen(document, scenario: LoomScenario(), diagnostics: diagnostics, profiler: profiler)
                if profiler != nil { lastProfiled = screen }
                return screen
            },
            renderPasses: { $0.updates },
            instructions: { counter += 50; return counter }
        )
        let report = try LoomProfileReport.measure(document: document, scenario: LoomScenario(), name: "feed", hooks: hooks)
        XCTAssertEqual(report.scenario, "feed")
        XCTAssertEqual(report.updateSlots, ["count"])
        XCTAssertEqual(report.phases.map(\.name), ["open", "update", "scroll"])
        XCTAssertEqual(report.phases.map(\.instructions), [50, 50, 50])
        XCTAssertGreaterThan(report.phases[0].layers, 0)
        XCTAssertGreaterThan(report.phases[0].flatLayers, 0)
        XCTAssertEqual(report.phases[2].renderPasses, 8)
        XCTAssertGreaterThan(report.phases[2].scrollDistance, 0)
        XCTAssertEqual(report.functions.count, 3)
        XCTAssertNil(lastProfiled?.runtime.profiler)
    }
}

import Foundation
import XCTest
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomDesktop) @testable import LoomTools

final class ContractAndRecordingPortableTests: XCTestCase {
    func testPortableContractTestsCatchValidBrokenAndConditionalFailures() throws {
        let contract = LoomComponentContract(
            name: "Probe",
            family: "test",
            version: 1,
            summary: "",
            parameters: ["h = 32"],
            events: ["open": [0]],
            ids: ["press"],
            roles: ["button"],
            sizes: ["press": ["height": "h"]],
            sample: ""
        )
        let valid = try LoomContractTests.run(
            ["Probe": contract],
            prelude: #"component Probe(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") } }"#
        )
        XCTAssertEqual(valid["passed"] as? Bool, true, "\(valid)")
        XCTAssertEqual(valid["checked"] as? Int, 1)
        XCTAssertEqual(valid["events"] as? Int, 1)

        let broken = try LoomContractTests.run(
            ["Probe": contract],
            prelude: #"component Probe(h = 32) { Text("Open").frame(height: 10).id("press") }"#
        )
        XCTAssertEqual(broken["passed"] as? Bool, false)
        let failureText = String(describing: broken["failures"])
        XCTAssertTrue(failureText.contains("event missing"), failureText)
        XCTAssertTrue(failureText.contains("missing role"), failureText)
        XCTAssertTrue(failureText.contains("measured"), failureText)

        let conditionalContract = LoomComponentContract(
            name: "Opt",
            family: "test",
            version: 1,
            summary: "",
            parameters: [],
            events: ["open": [0]],
            ids: ["label"],
            roles: [],
            sample: ""
        )
        let prelude = #"component Opt() { Text("Hi").id("label") }"#
        let compared = try LoomContractTests.run(
            ["Opt": conditionalContract],
            prelude: prelude,
            reference: prelude
        )
        XCTAssertEqual(compared["passed"] as? Bool, true, "\(compared)")
        let conditional = try XCTUnwrap(compared["conditional"] as? [String: [String]])
        XCTAssertEqual(conditional["Opt"], ["event missing open"])
    }

    func testPortableRecordingTraceValidationRingEvictionReplayAndExport() throws {
        let sensitive = try LoomCompiler.compile("""
        meta sensitive = true
        Text("Secret")
        """)
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: sensitive, seconds: 10, live: false))

        let document = try LoomCompiler.compile("""
        state n = 1
        state label = "Alice"
        on advance() { n = n + 1; label = "Bob" }
        Text(label).id("name")
        """)
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: document, seconds: 0, live: false))
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: document, seconds: 61, live: false))

        var now = 0.0
        let trace = try LoomRecordingTrace<Int>(document: document, seconds: 1, live: false, clock: { now })
        let session = try StubTestScreen(document, scenario: LoomScenario(), size: CGSize(width: 320, height: 240))
        let runtime = session.runtime
        try trace.attach(to: runtime)
        XCTAssertTrue(trace.isAttached(to: runtime))
        XCTAssertThrowsError(try trace.attach(to: runtime))

        func rows(for label: String) -> [[String: Any]] {
            [["kind": "text", "id": "name", "text": label, "depth": 0, "frame": [0, 0, 120, 20]]]
        }

        for step in 1...3 {
            now = Double(step)
            runtime.handle("advance")
            session.update()
            trace.capture(size: CGSize(width: 320, height: 240), slots: runtime.slots, scroll: step, scrollKey: nil, rows: rows(for: "Bob"))
        }
        XCTAssertEqual(trace.frames.count, 2)
        trace.detach()
        XCTAssertFalse(trace.isAttached(to: runtime))

        let last = try trace.replay(index: -1, anonymize: false, recording: false) { _, state in
            let text = state["label"]?.asString ?? ""
            return (rows(for: text), rows(for: text))
        }
        XCTAssertEqual(last["step"] as? Int, 1)
        XCTAssertEqual(last["matched"] as? Bool, true)
        XCTAssertEqual(last["geometryMatched"] as? Bool, true)
        XCTAssertEqual(last["complete"] as? Bool, true)
        XCTAssertEqual((last["state"] as? [String: Any])?["n"] as? Int, 4)
        XCTAssertEqual((last["state"] as? [String: Any])?["label"] as? String, "Bob")

        let prior = try trace.replay(direction: "back", anonymize: true, recording: false) { _, state in
            let text = state["label"]?.asString ?? ""
            return (rows(for: text), rows(for: text))
        }
        XCTAssertEqual(prior["step"] as? Int, 0)
        XCTAssertEqual(prior["anonymized"] as? Bool, true)
        XCTAssertEqual((prior["state"] as? [String: Any])?["label"] as? String, "xxx")
        let tree = try XCTUnwrap(prior["tree"] as? [[String: Any]])
        XCTAssertEqual(Set(tree.first?.keys.map { $0 } ?? []), ["kind", "frame", "depth"])

        let tempDir = try temporaryFolder()
        let exportedPath = try trace.export(to: tempDir)
        let exported = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: exportedPath))) as? [String: Any])
        XCTAssertEqual(exported["anonymized"] as? Bool, true)
        XCTAssertEqual((exported["steps"] as? [[String: Any]])?.count, 2)
    }

    func testProfileSummarySupportsCustomCountUnit() {
        let phase = LoomProfileReport.Phase(
            name: "open",
            instructions: nil,
            milliseconds: 5.0,
            memoryDeltaBytes: 1024,
            layers: 12,
            flatLayers: 7,
            evaluations: 20,
            renderPasses: 1,
            elementEvaluations: [:],
            dirtyCauses: [:],
            renderCauses: [:],
            scrollDistance: 0
        )
        let report = LoomProfileReport(scenario: "default", instrumentationAvailable: true, updateSlots: [], phases: [phase])
        XCTAssertTrue(report.summary(top: 5, unavailableReason: "macOS only").contains("12 layers (7 flat)"))
        XCTAssertTrue(report.summary(top: 5, unavailableReason: "macOS only", countUnit: "elements").contains("12 elements (7 flat)"))
    }

    private final class JournalStubScreen: StubTestScreen {
        var resizedWidths: [Double] = []
    }

    func testSharedContractsValidationJournalRecordingAndPreviewAssembly() throws {
        let dir = try temporaryFolder()

        let versioned = dir.appendingPathComponent("versioned.json")
        try Data(#"{"version":1,"contracts":{"Btn":{"component":"RealBtn","family":"test","version":1,"summary":"","parameters":[],"events":{},"ids":[],"roles":[],"sample":""}}}"#.utf8).write(to: versioned)
        let loaded = try LoomHostProfileFile.loadContracts(versioned, selecting: "Btn")
        XCTAssertEqual(loaded["Btn"]?.name, "RealBtn")
        XCTAssertThrowsError(try LoomHostProfileFile.loadContracts(versioned, selecting: "Missing"))

        for bad in [Double.nan, .infinity, 0, 4097] {
            XCTAssertThrowsError(try LoomTestState.validateWidth(bad))
            XCTAssertThrowsError(try LoomTestState.validateLayoutBounds(width: bad, inset: 0))
        }
        for badInset in [Double.nan, -1, 1025] {
            XCTAssertThrowsError(try LoomTestState.validateLayoutBounds(width: 320, inset: badInset))
        }
        let themed = try LoomTestState.validateThemes(base: LoomScenario(), width: 320, inset: 8) { scenario, inset in
            XCTAssertEqual(scenario.width, 320)
            XCTAssertEqual(inset, 8)
            return [["rule": "overflow"]]
        }
        XCTAssertEqual(themed.compactMap { $0["theme"] as? String }, ["light", "dark"])
        XCTAssertThrowsError(try LoomTestState.requireMatchedElement([], element: "missing"))
        XCTAssertEqual(try LoomTestState.requireMatchedElement([["id": "ok"]], element: "ok").count, 1)

        let doc = try LoomCompiler.compile(#"""
        state n = 0
        on bump() { n = n + 1 }
        Text("\(n)").id("count")
        """#)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .app))
        LoomTestState.disableTimers(on: runtime)
        XCTAssertNil(runtime.developerTimerClock?(.after, 1.0, {}))
        XCTAssertNil(runtime.developerAwaitClock?(1.0, {}))

        let registry = LoomLibraries()
        registry.declare(LoomLibrary(name: "demo", summary: "", functions: [LoomFunction("ping", [], kind: .action, summary: "")]))
        var fired = false
        registry.implementAction("demo.ping") { _, _ in fired = true }
        let actionDoc = try LoomCompiler.compile("import demo\nButton(\"Go\") { demo.ping() }", libraries: registry)
        let stubbed = LoomLibraries().merged(with: registry)
        LoomTestState.stubActions(in: stubbed, for: actionDoc, registry: registry)
        stubbed.callAction("demo.ping", [], LoomCall(send: { _, _ in }))
        XCTAssertFalse(fired)

        if LoomDiagnostics.isAvailable {
            var scenario = LoomScenario()
            scenario.actions = [.record(["handle": .string("bump")])]
            let okURL = dir.appendingPathComponent("ok.journal.json")
            let journal = try LoomJournal.capture(writing: okURL) { try JournalStubScreen(doc, scenario: scenario, diagnostics: $0, profiler: $1) }
            XCTAssertTrue(journal.entries.contains { $0.kind == "state" })
            XCTAssertTrue(FileManager.default.fileExists(atPath: okURL.path))

            var broken = LoomScenario()
            broken.actions = [.record(["tap": .string("absent")])]
            let errURL = dir.appendingPathComponent("err.journal.json")
            XCTAssertThrowsError(try LoomJournal.capture(writing: errURL) { try JournalStubScreen(doc, scenario: broken, diagnostics: $0, profiler: $1) })
            let saved = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: errURL)) as? [String: Any])
            let entries = try XCTUnwrap(saved["entries"] as? [[String: Any]])
            XCTAssertTrue(entries.contains { $0["kind"] as? String == "error" })
        }

        let trace = try LoomRecordingTrace<Int>(document: doc, seconds: LoomRecordingTrace<Int>.defaultDurationSeconds, live: false)
        let recSession = try JournalStubScreen(doc, scenario: LoomScenario())
        try trace.attach(to: recSession.runtime)
        trace.capture(size: CGSize(width: 200, height: 100), slots: recSession.runtime.slots, scroll: nil, scrollKey: nil, rows: [["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]])
        let replayed = try trace.recordScenario(recSession, width: 320, step: -1, element: nil, anonymize: false, resize: { $0.resizedWidths.append($1) }) { _, _ in
            ([["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]], [["kind": "text", "id": "count", "frame": [0, 0, 40, 20], "depth": 0]])
        }
        XCTAssertEqual(recSession.resizedWidths, [320])
        XCTAssertFalse(trace.isAttached(to: recSession.runtime))
        XCTAssertEqual(replayed["matched"] as? Bool, true)

        XCTAssertThrowsError(try LoomPreviewSheet.assemble([LoomPreviewSheet.Candidate](), capture: { _, _, _ in
            LoomPreviewSheet.CapturedTile(image: 0, pixels: .init(width: 10, height: 10), label: "a", rows: [])
        }, compose: { _, _ in Data([1]) }))
        let candidate = LoomPreviewSheet.Candidate(source: "", skin: "builtin", scenario: LoomScenario(), label: "a", scale: 1)
        XCTAssertThrowsError(try LoomPreviewSheet.assemble([candidate], capture: { _, c, _ in
            LoomPreviewSheet.CapturedTile(image: 0, pixels: .init(width: 10, height: 10), label: c.label, rows: [])
        }, compose: { _, _ in nil }))
        let assembled = try LoomPreviewSheet.assemble([candidate], capture: { _, c, _ in
            LoomPreviewSheet.CapturedTile(image: 0, pixels: .init(width: 10, height: 10), label: c.label, rows: [])
        }, compose: { _, _ in Data([1, 2, 3]) })
        XCTAssertEqual((assembled["variants"] as? [[String: Any]])?.count, 1)
    }
}

import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class DocumentCacheTests: DocumentCacheTestCase {
    static let source = """
    state items = map(range(48), i => ["v": i, "name": "row \\(i)", "on": i % 2 == 0])
    state k = 3
    state title = "Rows"
    func label(item, k) = item.on ? "\\(item.name) on \\(item.v * k + 1)" : "\\(item.name) off"
    func width(item, i, k) = [10 + k, 20 - i % 4][item.v % 3 == 0 ? 0 : 1]
    func fade(item, k) = ["full": 1, "dim": 0.5 + k * 0.01][item.v % 5 == 0 ? "full" : "dim"]
    on bump() { k = k + 1 }
    on rename(t) { title = t }
    VStack(spacing: 2) {
        Text(title).font(size: 15)
        for item, i in items {
            HStack(spacing: 4) {
                Text(label(item, k))
                Rect().frame(width: width(item, i, k), height: 4).opacity(fade(item, k))
            }
        }
    }
    """

    private func document(_ source: String = DocumentCacheTests.source) throws -> Document {
        try Document(data: LoomCompiler.compile(source).encoded())
    }

    private struct Snapshot: Equatable {
        var nodes: [Int32] = []
        var values: [String] = []
        var styles: [Style] = []
        var frames: [CGRect] = []
    }

    private func snapshot(_ runtime: LoomRustSession) -> Snapshot {
        LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 4000))
        var result = Snapshot()
        runtime.root.forEachDescendant {
            _ = $0.alignCode
            result.nodes.append($0.node)
            result.values.append("\($0.locals)")
            result.styles.append($0.storedStyle)
            result.frames.append($0.frame)
        }
        return result
    }

    private func run(_ runtime: LoomRustSession, _ steps: [(String, [Value])]) -> [Snapshot] {
        _ = runtime.flush()
        var out = [snapshot(runtime)]
        for (event, args) in steps {
            _ = runtime.handle(event, args)
            _ = runtime.flush()
            out.append(snapshot(runtime))
        }
        return out
    }

    private let steps: [(String, [Value])] = [("bump", []), ("rename", [.string("Renamed")]), ("bump", []), ("bump", [])]

    func testDisablingCacheRejectsAnInFlightPreparation() throws {
        let doc = try document()
        let owner = doc.cacheIdentity
        let pending = LoomPreparedDocument(doc, key: ObjectIdentifier(owner))
        LoomDocumentCache.isEnabled = false
        XCTAssertNil(LoomDocumentCache.registry.register(pending, owner: owner))
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 0)
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)
        LoomDocumentCache.isEnabled = true
        let fresh = try XCTUnwrap(LoomDocumentCache.prepared(doc))
        XCTAssertFalse(fresh === pending)
    }

    func testCachedDocumentsGiveTheSameStatesAndOutputAsAnUnsharedRuntime() throws {
        let doc = try document()
        LoomDocumentCache.isEnabled = false
        let reference = run(LoomRustSession(document: doc, trust: .app), steps)
        LoomDocumentCache.isEnabled = true
        let warm = LoomRustSession(document: doc, trust: .app)
        let first = run(warm, steps)
        let adopting = LoomRustSession(document: doc, trust: .app)
        let second = run(adopting, steps)
        XCTAssertEqual(first, reference)
        XCTAssertEqual(second, reference)
        XCTAssertEqual(adopting.slots, warm.slots)
        for trust in [LoomTrust.untrusted, .user] {
            LoomDocumentCache.isEnabled = false
            let plainRuntime = LoomRustSession(document: doc, trust: trust)
            let plain = run(plainRuntime, steps)
            LoomDocumentCache.isEnabled = true
            let sharedRuntime = LoomRustSession(document: doc, trust: trust)
            XCTAssertEqual(run(sharedRuntime, steps), plain, "\(trust)")
            XCTAssertEqual(sharedRuntime.stats.evaluations, plainRuntime.stats.evaluations, "\(trust)")
        }
    }

    func testDocumentsCompiledSeparatelyDoNotShare() throws {
        let a = try document()
        let b = try document()
        _ = LoomRustSession(document: a, trust: .app).flush()
        let other = LoomRustSession(document: b, trust: .app)
        _ = other.flush()
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 2)
    }

    func testAChangedDocumentIsANewEntry() throws {
        let doc = try document()
        _ = LoomRustSession(document: doc, trust: .app).flush()
        var edited = doc
        edited.exprs = try document(DocumentCacheTests.source.replacingOccurrences(of: "item.v * k + 1", with: "item.v * k + 2")).exprs
        let reloaded = LoomRustSession(document: edited, trust: .app)
        _ = reloaded.flush()
        var texts: [String] = []
        reloaded.root.forEachDescendant { texts.append($0.style.text) }
        XCTAssertTrue(texts.contains { $0.contains("row 2 on 8") })
    }

    func testReleasedDocumentsLeaveTheCache() throws {
        do {
            let doc = try document()
            _ = LoomRustSession(document: doc, trust: .app).flush()
        }
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 1)
        let kept = try document()
        _ = LoomRustSession(document: kept, trust: .app).flush()
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 1)
    }

    func testTheLeastRecentlyUsedDocumentIsEvicted() throws {
        LoomDocumentCache.documentLimit = 2
        let evictions = LoomDocumentCache.statistics.evictions
        let docs = try (0..<3).map { _ in try document() }
        for doc in docs.prefix(2) { _ = LoomRustSession(document: doc, trust: .app).flush() }
        _ = LoomRustSession(document: docs[0], trust: .app).flush()
        _ = LoomRustSession(document: docs[2], trust: .app).flush()
        let stats = LoomDocumentCache.statistics
        XCTAssertEqual(stats.documents, 2)
        XCTAssertEqual(stats.evictions - evictions, 1)
    }

    func testOversizedDocumentRespectsByteLimit() throws {
        let doc = try document()
        for limit in [0, 256] {
            LoomDocumentCache.purge()
            LoomDocumentCache.byteLimit = limit
            let runtime = LoomRustSession(document: doc, trust: .app)
            _ = runtime.flush()
            XCTAssertLessThanOrEqual(LoomDocumentCache.statistics.bytes, limit)
        }
    }

    func testOversizedDocumentPreservesSmallerEntry() throws {
        LoomDocumentCache.byteLimit = 512
        let small = try document("Rect()")
        let cached = try XCTUnwrap(LoomDocumentCache.prepared(small))
        let runtime = LoomRustSession(document: try document(), trust: .app)
        _ = runtime.flush()
        XCTAssertTrue(LoomDocumentCache.prepared(small) === cached)
    }

    func testTheByteLimitBoundsTheCache() throws {
        let docs = try (0..<3).map { _ in try document() }
        _ = LoomRustSession(document: docs[0], trust: .app).flush()
        let one = LoomDocumentCache.statistics.bytes
        XCTAssertGreaterThan(one, 0)
        LoomDocumentCache.byteLimit = one
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 1)
        LoomDocumentCache.byteLimit = one - 1
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 0)
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)

        let limit = one + one / 2
        LoomDocumentCache.byteLimit = limit
        for doc in docs { _ = LoomRustSession(document: doc, trust: .app).flush() }
        let stats = LoomDocumentCache.statistics
        XCTAssertLessThanOrEqual(stats.bytes, limit)
        XCTAssertEqual(stats.documents, 1)
        LoomDocumentCache.purge()
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 0)
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)
    }

    func testUntrustedViewsLeaveTheCacheSizeUnchanged() throws {
        let doc = try document()
        for trust in [LoomTrust.untrusted, .user] {
            var open: LoomRustSession? = LoomRustSession(document: doc, trust: trust)
            _ = run(open!, steps)
            let bytes = LoomDocumentCache.statistics.bytes
            open = nil
            XCTAssertEqual(LoomDocumentCache.statistics.bytes, bytes, "\(trust)")
        }
    }

    func testDisabledCacheSharesNothing() throws {
        let doc = try document()
        _ = LoomRustSession(document: doc, trust: .app).flush()
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 1)
        LoomDocumentCache.isEnabled = false
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 0)
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)
        _ = LoomRustSession(document: doc, trust: .app).flush()
        XCTAssertEqual(LoomDocumentCache.statistics.documents, 0)
    }
}

import Foundation
import LoomGeometry
import XCTest
@testable import LoomCompiler
@testable import LoomCore

class ZeroMeasurer: TextMeasurer {
    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
    func imageSize(_ element: Element) -> CGSize { .zero }
}

class DocumentCacheTestCase: XCTestCase {
    private var savedLimits: (documents: Int, bytes: Int, enabled: Bool)!

    override func setUp() {
        super.setUp()
        savedLimits = (LoomDocumentCache.documentLimit, LoomDocumentCache.byteLimit, LoomDocumentCache.isEnabled)
        LoomDocumentCache.purge()
        LoomDocumentCache.isEnabled = true
    }

    override func tearDown() {
        LoomDocumentCache.purge()
        LoomDocumentCache.documentLimit = savedLimits.documents
        LoomDocumentCache.byteLimit = savedLimits.bytes
        LoomDocumentCache.isEnabled = savedLimits.enabled
        super.tearDown()
    }
}

class FixedEnvironment: LoomEnvironment {
    let loomLocale: Locale
    let loomTimeZone: TimeZone

    init(locale: String, zone: String) {
        loomLocale = Locale(identifier: locale)
        loomTimeZone = TimeZone(identifier: zone) ?? .current
    }

    func localized(_ key: String) -> String { key }
}

func texts(_ e: Element) -> [String] {
    (e.kind == .text ? [e.style.text] : []) + e.children.flatMap(texts)
}

func texts(_ runtime: LoomRustSession) -> [String] { texts(runtime.root) }

private func compilationFailure(_ source: String) -> Error? {
    do { _ = try LoomCompiler.compile(source) }
    catch { return error }
    return nil
}

func diagnostic(_ source: String) -> String { compilationFailure(source).map { String(describing: $0) } ?? "compiled" }
func compileError(_ source: String) -> CompileError? { compilationFailure(source) as? CompileError }

func compileErrorMessage(_ source: String) -> String? {
    compilationFailure(source).map { ($0 as? CompileError)?.message ?? String(describing: $0) }
}

func same(_ a: Value?, _ b: Value?) -> Bool {
    switch (a, b) {
    case (nil, nil): return true
    case let (a?, b?): return KConstant.identical(a, b)
    default: return false
    }
}

func open(_ row: String, state: String = "") throws -> (runtime: LoomRustSession, list: Element) {
    let source = """
    state items = []
    \(state)
    ScrollView {
        List {
            for it in items key it.id { \(row) }
        }
    }
    """
    let items = (0..<8).map { Value.record(["id": .int($0), "title": .string("t\($0)")]) }
    let runtime = LoomRustSession(document: try LoomCompiler.compile(source), initialState: ["items": .list(items)], trust: .app)
    return (runtime, try XCTUnwrap(runtime.lazyForEaches.first))
}

func settle(_ e: Element) {
    e.dirty = []
    e.touched = false
    for c in e.children { settle(c) }
}

func same(_ a: Value, _ b: Value) -> Bool {
    switch (a, b) {
    case let (.double(x), .double(y)): return x.bitPattern == y.bitPattern || (x.isNaN && y.isNaN)
    case let (.list(x), .list(y)): return x.count == y.count && zip(x, y).allSatisfy { same($0, $1) }
    case let (.record(x), .record(y)): return x.keys == y.keys && zip(x.values, y.values).allSatisfy { same($0, $1) }
    default: return a == b
    }
}

class Fonts: LoomTextFontProvider {
    var family = "Georgia"

    func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? {
        guard style == "title" else { return nil }
        return LoomFont.named(family, size: size ?? 17)
    }
}

func frames(_ e: Element, _ out: inout [CGRect]) {
    for c in e.layoutChildren {
        out.append(c.frame)
        frames(c, &out)
    }
}

func testPage(_ source: String, state: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, encoded: Bool = false) throws -> LoomTestPage {
    let document = try LoomCompiler.compile(source, libraries: libraries)
    return LoomTestPage(document: encoded ? try Document(data: document.encoded()) : document, initialState: state, libraries: libraries, trust: trust)
}

func loomRuntime(_ source: String, state: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, encoded: Bool = false) throws -> LoomRustSession {
    let document = try LoomCompiler.compile(source, libraries: libraries)
    return LoomRustSession(document: encoded ? try Document(data: document.encoded()) : document, initialState: state, libraries: libraries, trust: trust, maximumElements: maximumElements)
}

func runtime(_ source: String) throws -> LoomRustSession { try loomRuntime(source, trust: .app, encoded: true) }

func root(_ source: String, _ state: [String: Value] = [:], trust: LoomTrust = .untrusted) throws -> Element {
    try loomRuntime(source, state: state, trust: trust).root
}

func list(_ rt: LoomRustSession) throws -> Element {
    try XCTUnwrap(rt.lazyForEaches.first)
}

func recordValue(_ fields: [String: Value]) -> Value { .record(LoomRecord(fields)) }

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }

    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}

func shadow(_ dx: Float, _ dy: Float, _ blur: Float, _ color: UInt32, inner: Bool = false, solid: Bool = false, cutOut: Bool = false) -> VectorShadow {
    var shadow = VectorShadow()
    (shadow.dx, shadow.dy, shadow.blur, shadow.color, shadow.isInner, shadow.isSolid, shadow.isCutOut) = (dx, dy, blur, color, inner, solid, cutOut)
    return shadow
}

extension LoomHostLayout {
    @discardableResult
    func probe(_ runtime: LoomRustSession, _ element: Element, _ proposal: CGSize, at origin: CGPoint? = nil) -> CGSize {
        var paths: [ObjectIdentifier: [Value]] = [:]
        guard runtime.prepareLayout(self), let path = runtime.pagePath(to: element, &paths) else { XCTFail("Missing page element"); return .zero }
        defer { runtime.measuring = nil }
        var request: [Value] = [.string("hostElement"), .list(path), .double(proposal.width), .double(proposal.height), .bool(element.kind == .text && element.textMeasureWidth.isNaN)]
        if let origin { request += [.double(origin.x), .double(origin.y)] }
        guard var reply = runtime.handle?.observe(request), let size = reply.size(), let frame = reply.rect(), let measured = reply.size(), let count = reply.count(),
              let range = reply.byte().flatMap(MeasureWidthRange.init(rawValue:)), reply.isAtEnd else { XCTFail("Missing element layout"); return .zero }
        measureCount += count
        if origin != nil {
            _ = runtime.adoptFrames(runtime, placed: true)
            element.frame = frame
        } else { element.setMeasurement(measured, size, range) }
        return size
    }

    func place(_ runtime: LoomRustSession, _ element: Element, _ frame: CGRect) {
        probe(runtime, element, frame.size, at: frame.origin)
    }
}

extension LoomRustSession {
    func projectedLocals(_ list: Element) -> [[Value]]? {
        var result: [[Value]] = []
        for i in 0..<list.rowCount where !list.isLazyRowRealized(i) {
            guard var reply = handle?.observe([.string("findRowTree"), .int(Int(list.node)), .int(i), .null, .int(2048)]),
                  reply.value() != nil, let row = reply.readTree(document) else { return nil }
            result.append(row.locals)
        }
        return result
    }

    func headers(_ list: Element) throws -> (sticky: [Int]?, fixed: Bool) {
        let id = try XCTUnwrap(list.scrollInstance)
        var reply = try XCTUnwrap(handle?.observe([.string("stickyRows"), .int(Int(truncatingIfNeeded: id))]))
        let fixed = try XCTUnwrap(reply.byte()) != 0
        let sticky = try XCTUnwrap(reply.counts())
        XCTAssertTrue(reply.isAtEnd)
        return (sticky.isEmpty && list.sectionRows?.isEmpty == false ? nil : sticky, fixed)
    }
}

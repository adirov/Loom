import Foundation
import LoomCompiler
import LoomGeometry
import XCTest
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI

class TintedArtwork: LoomHostedArtwork {
    let tint: LoomColor
    var playback: [Bool] = []

    init(_ tint: LoomColor) {
        self.tint = tint
        super.init()
    }

    override func playbackChanged() { playback.append(isPlayable) }
}

class FixedShaper: LoomTextShaper {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        (0 ..< text.utf16.count).map { LoomGlyphCluster(range: NSRange(location: $0, length: 1), advance: 10) }
    }
}

func image() throws -> LoomPixelImage {
    #if canImport(CoreGraphics)
    return try XCTUnwrap(CGContext(data: nil, width: 2, height: 2, bitsPerComponent: 8, bytesPerRow: 8, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage())
    #else
    return try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 0, count: 16)))
    #endif
}

class PlainHostLayer: LoomHostLayer {
    var frame = CGRect.zero
    var bounds = CGRect.zero
    var isHidden = false
    func removeFromSuperlayer() {}
}

class Picture {}

func appKitRecording(_ name: String) throws -> Data {
    let tests = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
    return try Data(contentsOf: tests.appendingPathComponent("Fixtures/\(name).json"))
}

struct RecordingComparison {
    private var failures: [String] = []
    private var comparisons = 0

    mutating func exact(_ label: String, _ actual: Double, _ expected: Double) {
        comparisons += 1
        if actual.bitPattern != expected.bitPattern { failures.append("\(label) \(actual) expected \(expected)") }
    }

    mutating func exact(_ label: String, _ x: Double, _ y: Double, _ expected: [Double]) {
        exact("\(label) x", x, expected[0])
        exact("\(label) y", y, expected[1])
    }

    mutating func flag(_ label: String, _ actual: Bool, _ expected: Bool) {
        comparisons += 1
        if actual != expected { failures.append("\(label) \(actual) expected \(expected)") }
    }

    func report(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertGreaterThan(comparisons, 0, file: file, line: line)
        XCTAssertTrue(failures.isEmpty, "\(failures.count) of \(comparisons) differ, first: \(failures.prefix(10).joined(separator: "\n"))", file: file, line: line)
    }
}

class PlainShaper: LoomTextShaper {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        text.utf16.indices.enumerated().map { LoomGlyphCluster(range: NSRange(location: $0.offset, length: 1), advance: 10 + style.kern) }
    }
}

func root<Result>(_ source: String, _ read: (Element) throws -> Result) throws -> Result {
    let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app)
    return try withExtendedLifetime(runtime) { try read(XCTUnwrap(runtime.root)) }
}

class Item {}

func pixel(_ image: LoomPixelImage?, _ x: Int, _ y: Int) throws -> [UInt8] {
    let grid = try XCTUnwrap(XCTUnwrap(image).bgraPixels(space: LoomRasterSpace.sRGB)), start = y * grid.bytesPerRow + x * 4
    return Array(grid.pixels[start ..< start + 4])
}

#if LOOM_PORTABLE
func view(_ source: String) throws -> LoomView {
    LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
}

func numbers(_ keys: [Int]) -> Value { .list(keys.map { .int($0) }) }

class TestSurface {
    let session: LoomLayoutSession
    var inputCaptureHint: String?

    init(_ request: LoomViewSurfaceRequest, measurer: TextMeasurer = ZeroTextMeasurer(), visibleRowsOnly: Bool = false, maximumElements: Int = LoomRuntimeLimits.elements) {
        session = LoomLayoutSession(document: request.document, state: request.state, measurer: measurer, environment: request.environment,
                                    libraries: request.context.libraries, trust: request.trust, maximumElements: maximumElements, visibleRowsOnly: visibleRowsOnly)
    }

    init(plain request: LoomViewSurfaceRequest) { session = LoomPlainSurface(request).session }

    func wear(_ theme: LoomTheme) {}
}

class HeldMotionTestCase: XCTestCase {
    var now = 0.0
    var motionSteps: Int { 1 }

    override func setUp() {
        super.setUp()
        now = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { [unowned self] in now }
    }

    override func tearDown() {
        pass(1000, steps: 1)
        LoomHostMotion.now = { LoomHostClock.now }
        super.tearDown()
    }

    func pass(_ seconds: Double, steps: Int? = nil) {
        let count = max(1, steps ?? motionSteps)
        for _ in 0 ..< count {
            now += seconds / Double(count)
            LoomHostMotion.advance(to: now)
        }
    }
}

final class TestPlaybackControl: LoomHostProvider, LoomNativePlaybackControl {
    var playsInBackgroundWindow = false
    var clipsToScrollViewport: Bool
    var changes: [Bool] = []
    let nativeHost: LoomHost = LoomHostView(frame: .zero)

    init(clipsToScrollViewport: Bool = false) { self.clipsToScrollViewport = clipsToScrollViewport }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    func setPlayable(_ playable: Bool) { changes.append(playable) }
}

final class TestMorphSourceView: LoomHostView, LoomMorphHoldObserving, LoomMorphCornerProviding {
    var holds: [Bool] = []
    var morphCornerRadius: CGFloat { get { cornerRadius } set { cornerRadius = newValue } }
    var morphCorners: LoomPlatformCorners { get { maskedCorners } set { maskedCorners = newValue } }
    func morphHoldDidChange(_ isHeld: Bool) { holds.append(isHeld) }
}

final class TestLiveLandingSource: LoomHostView, LoomMorphLiveLandingSource {
    let morphLandingLayer: LoomPlatformLayer? = SimpleLayer()
}

final class TestTrackedPage: LoomHostView {
    var windowMoves = 0
    override func viewDidMoveToWindow() { windowMoves += 1 }
}

final class TestModalContent: LoomDocumentModalContent {
    let page = TestTrackedPage(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
    var view: LoomPlatformView { page }
    let chrome: Document
    var modalFrame: CGRect
    var modalSize = CGSize(width: 300, height: 200)
    var modalTraits = LoomDocumentModal.Traits()
    var modalCornerRadius: CGFloat = 10
    var modalBackgroundColor: LoomColor?
    var events: [String] = []
    var isDetached = false
    var border: Double?
    var handlesEscape = true
    weak var modal: LoomDocumentModal?

    init(_ chrome: Document, modalFrame: CGRect = CGRect(x: 0, y: 0, width: 300, height: 200), background: LoomColor? = nil, border: Double? = nil, handlesEscape: Bool = true) {
        (self.chrome, self.modalFrame, self.modalBackgroundColor, self.border, self.handlesEscape) = (chrome, modalFrame, background, border, handlesEscape)
    }

    func modalChrome(bounds: CGSize) -> LoomDocumentModal.Chrome {
        var state: [String: Value] = ["requested": LoomDocumentModal.requested(modalSize), "bw": .double(bounds.width), "bh": .double(bounds.height)]
        if let border { state["line"] = .double(border) }
        return .init(document: chrome, state: state, context: LoomUIContext(theme: .light, localize: { $0 }))
    }

    func modalAttach(_ modal: LoomDocumentModal?, window: LoomHostWindow) { self.modal = modal; isDetached = modal == nil; events.append(modal == nil ? "detach" : "attach") }
    func modalLoad() { events.append("load") }
    func modalWillAppear() { events.append("willAppear") }
    func modalDidAppear(_ animated: Bool) { events.append("didAppear") }
    func modalWillDisappear() { events.append("willDisappear") }
    func modalDidDisappear() { events.append("didDisappear") }
    func modalLayout(_ frame: CGRect, duration: Double?, curve: String) { view.frame = frame }
    func modalDidResize(_ size: CGSize, animated: Bool) { modalSize = size }

    func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult? {
        events.append(action)
        guard handlesEscape, action == "askEscape" else { return nil }
        modal.dismiss()
        return .invoked
    }

    func modalFirstResponder() -> LoomFocusTarget? { view }
}

final class TestWindowSystem: LoomWindowSystem {
    var occluded: Bool?
    var visibleFrame: CGRect?
    var exclusionResult = true
    var fullScreen: Bool?
    var covers = false
    var open = true
    var isComposingText = false
    var rects: [CGRect?] = []
    var titles: [String] = []
    var performed: [ObjectIdentifier] = []

    init(occluded: Bool? = nil, visibleFrame: CGRect? = nil, open: Bool = true) {
        (self.occluded, self.visibleFrame, self.open) = (occluded, visibleFrame, open)
    }

    func isOccluded(_: LoomViewWindow) -> Bool? { occluded }
    func visibleScreenFrame(of _: LoomViewWindow) -> CGRect? { visibleFrame }
    func setCaptureExclusion(_ rect: CGRect?, of _: LoomViewWindow) -> Bool { rects.append(rect); return exclusionResult }
    func isFullScreen(_: LoomViewWindow) -> Bool? { fullScreen }
    func titleChanged(of window: LoomViewWindow) { titles.append(window.title) }
    func hasSheetOrMenu(_: LoomViewWindow) -> Bool { covers }
    func isOpen(_: LoomViewWindow) -> Bool { open }

    func perform(in window: LoomViewWindow, _ work: () -> Void) {
        performed.append(ObjectIdentifier(window))
        work()
    }
}
#endif

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }
}

@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class ZGlideProbe: OpenStageTestCase {
    private let size = CGSize(width: 300, height: 400)
    private var view: LoomView!
    private var time = 0.0

    private static func source(_ anchor: String, _ extra: String) -> String { """
    state rows = []
    state sent = 0
    state tall = 0
    state extra = 7.3
    state over = 0
    ScrollView(\(anchor)) { List(spacing: 0) { for r in rows key r {
        VStack(spacing: 0, alignment: .leading) {
            Text(r <= sent ? "Message \\(r) sent" : "Message \\(r) ...").font(size: 13)
            Text("second").font(size: 11.5)
            if r <= tall { Rect().frame(width: 40, height: extra) }
        \(extra)}.padding(v: 3.7).fillWidth().background(over == r ? "#223344" : "#ffffff").onHover { over = r }.id("row\\(r)")
    } } }.fillWidth().fillHeight().id("list")
    """ }

    override func setUpWithError() throws {
        try super.setUpWithError()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
        time = LoomHostMotion.now()
    }
    override func tearDown() { view = nil; super.tearDown() }

    private func run(_ name: String, anchor: String = "anchor: .bottom", extra: String = "", rate: Double = 60, scale: Double = 1, inset: CGFloat = 0, rows: Double = 0, late: ((Int, Int) -> Void)? = nil, during: @escaping (Int, Int) -> Void = { _, _ in }) throws {
        hold(LoomHostMotion.now, { self.time }) { LoomHostMotion.now = $0 }
        window = LoomViewWindow(size: size)
        stage = try DesktopStage(window, title: "Glide")
        view = LoomView(document: try LoomCompiler.compile(Self.source(anchor, extra)), context: LoomUIContext(theme: .light, localize: { $0 }),
                        initialState: ["rows": .list((0..<40).map(Value.int)), "sent": .int(39)], frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.setScrollInsets(top: 0, bottom: inset)
        func draw(_ between: () -> Void = {}) { _ = RunLoop.main.run(mode: .default, before: .distantPast); between(); stage.arrange(in: self.size, scale: scale, time: self.time); stage.screen.frame(self.size, scale: scale, time: self.time) }
        for _ in 0..<3 { draw() }
        let list = try XCTUnwrap(view.firstScroll())
        view.scroll(list, toOffset: list.maxScrollOffset, animated: false)
        for _ in 0..<3 { draw() }
        var results: [String] = []
        for n in 0..<4 {
            let at = view.scrollPosition(of: list)
            view.setScrollPosition(at, updateImmediately: false)
            view.runtime.set("rows", .list((0..<(41 + n)).map(Value.int)))
            if rows > 0 { view.updateNow(movingRows: rows) } else { view.updateNow() }
            view.setScrollPosition(nil)
            var landed: Bool?, ended = 0, trail: [String] = []
            let started = time
            view.scroll(list, toOffset: list.maxScrollOffset, animated: true, duration: 0.2, timing: .named("easeOut")) { landed = $0; ended = Int((self.time - started) * 1000) }
            var last: (CGFloat, CGFloat)?, aims = "", stale = 0
            for f in 0..<Int(0.7 * rate) {
                time += 1 / rate
                during(n, f)
                let flight = view.scrolling.moves.first?.flight
                if let flight, flight.shown != list.scrollOffset.y { trail.append("f\(f) before draw: shown \(flight.shown) list \(list.scrollOffset.y)") }
                if let m = self.view.scrolling.moves.first { aims = "asked \(m.asked) to \(m.flight.to)" }
                draw { late?(n, f) }
                if (self.view.surface as? Screen)?.hostedPage?.framesCurrent == false { stale += 1 }
                if let now = view.scrolling.moves.first?.flight, now.shown != list.scrollOffset.y { trail.append("f\(f) after draw: shown \(now.shown) list \(list.scrollOffset.y) to \(now.to)") }
                last = (list.scrollOffset.y, list.maxScrollOffset)
                _ = flight
            }
            results.append("\(landed.map(String.init) ?? "none")@\(ended)ms left \(String(format: "%.4f", Double(last!.1 - last!.0))) \(aims) stale \(stale)" + (trail.isEmpty ? "" : " | " + trail.prefix(2).joined(separator: "; ")))
        }
        print("CASE \(name)"); results.forEach { print("   ", $0) }
    }

    func testSpin() throws { for s in [1.0, 1.25] { try run("something keeps turning \(s)", extra: "if r > sent { Rect().frame(width: 9, height: 9).keyframes(rotation: [0, 360], duration: 1, repeat: true) }", scale: s) } }
    func testSizes() throws { for h in [0.3, 0.45, 0.6, 1.0, 7.3] { try run("row grows by \(h) after 50 ms") { n, f in if f == 0 { self.view.runtime.set("extra", .double(h)) }; if f == 3 { self.view.runtime.set("tall", .int(40 + n)) } } } }
    func testMoving() throws { for rate in [60.0, 240] {
        try run("rows slide with the update \(rate)", rate: rate, rows: 0.2)
        try run("rows slide, text changes at 50 ms \(rate)", rate: rate, rows: 0.2) { n, f in if f == Int(rate / 20) { self.view.runtime.set("sent", .int(40 + n)) } }
        try run("rows slide, host reads every frame \(rate)", rate: rate, rows: 0.2) { n, f in self.view.surface.wakeForReading() }
        try run("rows still, host reads every frame \(rate)", rate: rate) { n, f in self.view.surface.wakeForReading() }
        try run("text every frame, host reads \(rate)", rate: rate) { n, f in self.view.runtime.set("sent", .int(39 + n + f % 2)); self.view.surface.wakeForReading() }
    } }
    func testMouse() throws { for rate in [60.0, 240] { try run("mouse moves over rows \(rate)", rate: rate) { n, f in _ = self.stage.screen.move(CGPoint(x: 100, y: 100 + CGFloat(f % 7) * 20), held: false) } } }
    private func wake(_ note: String) {
        guard let list = view.scrolling.moves.first?.scroll, let shown = view.scrolling.moves.first?.flight.shown else { return }
        let before = list.scrollOffset.y, pending = view.runtime.hasPendingChanges
        view.surface.wakeForReading()
        if list.scrollOffset.y != before || note.hasPrefix("!") { print("     wake \(note): \(before) -> \(list.scrollOffset.y), glide showed \(shown), end \(list.maxScrollOffset), pending \(pending)") }
    }
    func testWake() throws { let rate = 60.0
        for at in [1, 3, 6, 9, 10, 11] {
            try run("text once at frame \(at), then a read", rate: rate) { n, f in if f == at { self.view.runtime.set("sent", .int(40 + n)); self.wake("f\(f)") } }
            try run("height once at frame \(at), then a read", rate: rate) { n, f in if f == at { self.view.runtime.set("tall", .int(40 + n)); self.wake("f\(f)") } }
        }
        try run("republish at 50 ms, read before the update", rate: rate) { n, f in
            guard f == 3, let list = self.view.firstScroll() else { return }
            self.view.setScrollPosition(self.view.scrollPosition(of: list), updateImmediately: false)
            self.view.runtime.set("sent", .int(40 + n)); self.wake("republish"); self.view.updateNow(); self.view.setScrollPosition(nil)
        }
        try run("no update in the run loop: text at frame 11", rate: rate) { n, f in if f == 11 { self.view.runtime.set("sent", .int(40 + n)) } }
        for h in [50.0, 100, 300] { try run("an earlier row changes, inset \(h)", rate: rate, inset: CGFloat(h)) { n, f in if f == 3 { self.view.runtime.set("tall", .int(20 + n)); self.wake("f3") } } }
    }
    private func spare(_ name: String, rate: Double = 60, _ change: @escaping (Int, Int) -> Void) throws { try run(name, rate: rate, during: change) }
    func testCross() throws {
        for f0 in [2, 3, 6, 10, 11] {
            try spare("A text at frame \(f0), read before updateNow") { n, f in if f == f0 { self.view.runtime.set("sent", .int(40 + n)); self.wake("f\(f)") } }
            try spare("B newest row grows at \(f0), read before updateNow") { n, f in if f == 0, n == 0 { self.view.runtime.set("extra", .double(0.2)) }; if f == f0 { self.view.runtime.set("tall", .int(40 + n)); self.wake("f\(f)") } }
            try spare("C next row arrives at \(f0), read before updateNow") { n, f in if f == f0 { self.view.runtime.set("rows", .list((0..<(41 + n)).map(Value.int) + [.int(900 + n)])); self.wake("f\(f)") } }
        }
    }
    func testAlone() throws {
        for f0 in [2, 10, 11, 12] {
            try run("no host read, text changes right before the frame \(f0)", late: { n, f in if f == f0 { self.view.runtime.set("sent", .int(40 + n)) } })
            try run("no host read, row grows right before the frame \(f0)", late: { n, f in if f == f0 { self.view.runtime.set("extra", .double(0.2 + Double(n) / 10)) } }) { n, f in if f == 0, n == 0 { self.view.runtime.set("tall", .int(60)) } }
        }
    }
    func testAnchor() throws {
        for anchor in ["anchor: .bottom", ""] { for scale in [1.0, 1.25] {
            try run("text changes right before frame 11, '\(anchor)' x\(scale)", anchor: anchor, scale: scale, late: { n, f in if f == 11 { self.view.runtime.set("sent", .int(40 + n)) } })
            try run("same change, updateNow runs first, '\(anchor)' x\(scale)", anchor: anchor, scale: scale, late: { n, f in if f == 11 { self.view.runtime.set("sent", .int(40 + n)); self.view.updateNow() } })
        } }
        for rate in [60.0, 165, 240] { try run("text changes before every frame \(rate)", rate: rate, late: { n, f in self.view.runtime.set("sent", .int(39 + n + f % 2)) }) }
    }
    func testLate() throws {
        for from in [0, 5, 9, 10, 11] { try run("text each frame from \(from), read after", rate: 60) { n, f in if f >= from, f < 14 { self.view.runtime.set("sent", .int(39 + n + f % 2)); self.wake("f\(f)") } } }
        try run("text at 10 only (away), 11 (back)", rate: 60) { n, f in if f == 10 || f == 11 { self.view.runtime.set("sent", .int(39 + n + (f + 1) % 2)); self.wake("!f\(f)") } }
        try run("text at 11 only", rate: 60) { n, f in if f == 11 { self.view.runtime.set("sent", .int(40 + n)); self.wake("!f\(f)") } }
        try run("text at 11 only, no change", rate: 60) { n, f in if f == 11 { self.view.runtime.set("sent", .int(39 + n)); self.wake("!f\(f)") } }
    }
    func testEvery() throws { for rate in [60.0, 165, 240] { for s in [1.0, 1.25] {
        try run("text changes every frame \(Int(rate)) Hz x\(s)", rate: rate, scale: s) { n, f in self.view.runtime.set("sent", .int(39 + n + f % 2)) }
        try run("row height changes once, \(Int(rate)) Hz x\(s)", rate: rate, scale: s) { n, f in if f == Int(rate * 0.19) { self.view.runtime.set("tall", .int(40 + n)) } }
        try run("host reads frames each step, \(Int(rate)) Hz x\(s)", rate: rate, scale: s) { n, f in _ = (self.view.surface as? Screen)?.hostedPage.map { $0.framesCurrent }; if let screen = self.view.surface as? Screen { _ = screen.runtime.adoptFrames(screen.runtime) } }
    } } }
    func testRates() throws { for rate in [165.0, 240] { try run("plain \(Int(rate)) Hz", rate: rate) } }
    func testPlain() throws { for s in [1.0, 1.25, 2] { try run("plain \(s)", scale: s); try run("plain no anchor \(s)", anchor: "", scale: s) } }
    func testInset() throws { try run("inset", inset: 52) }
    func testStatus() throws { for s in [1.0, 1.25] { try run("status changes mid flight \(s)", scale: s) { n, f in if f == 3 { self.view.runtime.set("sent", .int(40 + n)) } } } }
    func testGrows() throws { for s in [1.0, 1.25] { try run("row grows mid flight \(s)", scale: s) { n, f in if f == 3 { self.view.runtime.set("tall", .int(40 + n)) } } } }
    func testRepublish() throws {
        try run("host updates with hold mid flight") { n, f in
            guard f == 3, let list = self.view.firstScroll() else { return }
            self.view.setScrollPosition(self.view.scrollPosition(of: list), updateImmediately: false)
            self.view.runtime.set("sent", .int(40 + n)); self.view.updateNow(); self.view.setScrollPosition(nil)
        }
    }
    func testPointer() throws {
        try run("reads offsets each frame") { _, _ in if let list = self.view.firstScroll() { _ = self.view.visualScrollOffset(of: list); _ = self.view.restingScrollOffset(of: list) } }
    }
}

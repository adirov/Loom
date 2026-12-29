@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class ConfettiAndLettersTests: DesktopTextTestCase {

    override var size: CGSize { CGSize(width: 320, height: 240) }
    override var holdsClock: Bool { true }

    private func run(_ screen: Screen, _ seconds: Double) {
        for _ in 0..<Int((seconds * 60).rounded()) {
            time += 1.0 / 60
            screen.frame(size, scale: 1, time: time)
        }
    }

    private func picture(_ source: String, _ act: (Screen) throws -> Void = { _ in }) throws -> Data {
        let screen = try open(source)
        try act(screen)
        return try paintedData(size) { _ in screen.frame(self.size, scale: 1, time: self.time) }
    }

    private func act(_ screen: Screen, _ name: String, _ args: [Value] = []) {
        _ = screen.runtime.handle(name, args)
        screen.frame(size, scale: 1, time: time)
    }

    func testBurstAndConfettiRenderFadeStopFramesAndSettleOnce() throws {
        let source = """
        import p2d
        state rests = 0
        on settle() { rests += 1 }
        on colors() { p2d.burst(160, 120, 40, 700, ["#ff0000", "#00ff00"]) }
        on shower() { p2d.confetti(20) }
        on bad(x) { p2d.burst(x, 100, 10) }
        on fire() { p2d.burst(160, 120, 40, 700) }
        Physics(gravity: [0, 1200]) {
            Rect().frame(width: 40, height: 40).offset(x: 10, y: 10).opacity(0)
        }.frame(width: 320, height: 240).id("world")
        """
        let screen = try open(source)
        func particles() throws -> (total: Int, colors: [Int]) {
            var r = try XCTUnwrap(screen.hostedPage?.observe([.string("confetti"), .string("world")]))
            return try (XCTUnwrap(r.count()), XCTUnwrap(r.counts()))
        }
        func steps() throws -> UInt64 {
            var r = try XCTUnwrap(screen.hostedPage?.observe([.string("physicsStats")]))
            _ = r.slice(8)
            return try XCTUnwrap(r.integer(8))
        }
        act(screen, "colors")
        let first = try particles()
        XCTAssertEqual(first.total, 40)
        XCTAssertEqual(first.colors.count, 40)
        XCTAssertTrue(first.colors.allSatisfy { $0 == 0xFF0000 || $0 == 0x00FF00 })
        act(screen, "shower")
        XCTAssertEqual(try particles().total, 60)
        act(screen, "bad", [.double(.nan)])
        XCTAssertEqual(try particles().total, 60)

        run(screen, 5.0)
        XCTAssertEqual(try particles().total, 0)
        XCTAssertTrue(try particles().colors.isEmpty)
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))
        XCTAssertTrue(screen.clock.frames.isEmpty)
        XCTAssertEqual(screen.hostedPage?.isMoving, false)
        XCTAssertNil(screen.hostedPage?.nextWake)
        XCTAssertNil(screen.clock.next)

        let before = try steps()
        run(screen, 0.5)
        XCTAssertEqual(try steps(), before)
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))

        func burst(_ screen: Screen) { act(screen, "fire") }
        let empty = try picture(source)
        XCTAssertNotEqual(try picture(source, burst), empty)
        XCTAssertEqual(try picture(source) { burst($0); self.run($0, 5) }, empty)
    }

    func testPiecesStayInsideTheirContainer() throws {
        func source(cover: Bool) -> String {
            """
            import p2d
            on fire() { p2d.burst(50, 30, 200, 500) }
            ZStack {
                Rect().fill("#ffffff").frame(width: 320, height: 240)
                Physics(gravity: [0, 1200], bounds: false) {
                    Rect().frame(width: 20, height: 20).opacity(0)
                }.frame(width: 100, height: 60).offset(x: 20, y: -30)
                \(cover ? "Rect().fill(\"#000000\").frame(width: 100, height: 60).offset(x: 20, y: -30)" : "")
            }.frame(width: 320, height: 240)
            """
        }
        func burst(_ screen: Screen) {
            act(screen, "fire")
            run(screen, 0.4)
        }
        XCTAssertNotEqual(try picture(source(cover: false), burst), try picture(source(cover: false)))
        XCTAssertEqual(try picture(source(cover: true), burst), try picture(source(cover: true)))
    }

    func testParticleLimitFollowsTrustLevel() throws {
        let source = """
        import p2d
        on fire() { p2d.burst(100, 100, 1000, 500) }
        Physics(gravity: [0, 1200]) {
            Rect().frame(width: 20, height: 20).opacity(0)
        }.frame(width: 320, height: 240).id("world")
        """
        for (trust, count) in [(LoomTrust.untrusted, 300), (.app, 1000)] {
            let screen = try open(source, trust: trust)
            act(screen, "fire")
            var reply = try XCTUnwrap(screen.hostedPage?.observe([.string("confetti"), .string("world")]))
            XCTAssertEqual(reply.count(), count)
        }
    }

    private func letters(_ screen: Screen) throws -> [Int] {
        var reply = try XCTUnwrap(screen.hostedPage?.observe([.string("letterStats")]))
        return try [XCTUnwrap(reply.count()), XCTUnwrap(reply.count())]
    }

    func testLettersActionsRenderReturnAndSettleOnce() throws {
        let source = """
        import p2d
        state rests = 0
        on settle() { rests += 1 }
        on jump() { p2d.jump("msg") }
        on throwAgain() { p2d.push("msg", 20, -40); p2d.velocity("msg", 0, -120); p2d.spin("msg", 90); p2d.toss("msg") }
        Physics(gravity: [0, 1500]) {
            Text("Hover me").font(24).padding(20).offset(x: 40, y: 120).letters().id("msg")
        }.frame(width: 320, height: 240).id("world")
        """
        let screen = try open(source)
        XCTAssertEqual(try letters(screen), [0, 0])
        XCTAssertTrue(screen.clock.frames.isEmpty)
        act(screen, "jump")
        XCTAssertEqual(try letters(screen), [1, 7])
        run(screen, 0.15)
        XCTAssertEqual(try letters(screen), [1, 7])
        act(screen, "throwAgain")
        XCTAssertEqual(try letters(screen), [1, 7])

        run(screen, 7.0)
        XCTAssertEqual(try letters(screen), [0, 0])
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))
        XCTAssertTrue(screen.clock.frames.isEmpty)
        XCTAssertNil(screen.clock.next)
        XCTAssertEqual(screen.hostedPage?.isMoving, false)
        XCTAssertNil(screen.hostedPage?.nextWake)

        run(screen, 0.5)
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))

        func jump(_ screen: Screen) { act(screen, "jump") }
        let plain = try picture(source)
        XCTAssertNotEqual(plain, try picture(source.replacingOccurrences(of: "Hover me", with: " ")))
        XCTAssertNotEqual(try picture(source) { jump($0); self.run($0, 0.15) }, plain)
        XCTAssertEqual(try picture(source) { jump($0); self.run($0, 7) }, plain)
    }

    func testLettersPreserveWrapRTLAndRichStyles() throws {
        func frames(_ text: String) throws -> [CGRect] {
            let screen = try open("""
            import p2d
            Physics(gravity: [0, 1500]) {
                \(text).letters().id("msg")
            }.frame(width: 320, height: 240)
            """)
            var reply = try XCTUnwrap(screen.hostedPage?.observe([.string("physicalLetters"), .string("msg")]))
            return try XCTUnwrap(reply.items(minimum: 32) { $0.rect() })
        }
        let wrapped = try frames(#"Text("one two three four").font(20).frame(width: 90).lineLimit(0)"#)
        XCTAssertGreaterThan(Set(wrapped.map { $0.midY.rounded() }).count, 1)
        let centers = try frames(#"Text("مرحبا").font(22)"#).map(\.midX)
        XCTAssertEqual(centers.count, 5)
        XCTAssertEqual(centers, centers.sorted(by: >))
        XCTAssertEqual(try frames(#"Text { Span("Hi").background(.red) }.font(20)"#).count, 2)
    }

    func testTextChangeEndsActiveLettersAndFreesBodies() throws {
        let screen = try open("""
        import p2d
        state label = "Hello"
        on jump() { p2d.jump("msg") }
        Physics(gravity: [0, 1500]) {
            Text(label).font(20).letters().id("msg")
        }.frame(width: 320, height: 240)
        """)
        act(screen, "jump")
        XCTAssertEqual(try letters(screen), [1, 5])

        screen.runtime.set("label", .string("World!"))
        screen.frame(size, scale: 1, time: time + 1.0 / 60)
        XCTAssertEqual(try letters(screen), [0, 0])
    }

    func testDocumentWithoutPhysicsHasNoWorldOrFrames() throws {
        let screen = try open("Text(\"plain\").padding(12)")
        var reply = try XCTUnwrap(screen.hostedPage?.observe([.string("physicsStats")]))
        XCTAssertEqual(reply.count(), 0)
        XCTAssertTrue(screen.clock.frames.isEmpty)
        XCTAssertNil(screen.clock.next)
    }
}

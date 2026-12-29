@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class SecretReleaseTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 400, height: 200) }

    private func isKept(_ id: UInt32) -> Bool { loom_text_ascent(id) > 0 }

    private func open(_ modifiers: String) throws -> Screen {
        try super.open("""
        state waits = true
        state gone = ""
        state slot = "code"
        VStack {
            VStack { Text("").secretText(slot)\(modifiers).hidden(gone == "text").id("word") }.hidden(gone == "view")
        }
        """)
    }

    private func draw(_ screen: Screen, secret: String?, at time: Double) {
        screen.setSecretText(secret, for: "code")
        screen.frame(size, scale: 1, time: time)
    }

    private func block(_ screen: Screen) throws -> TextBlock {
        let e = try element(screen, "word")
        return screen.painter.look(e).text(e, screen.type, width: e.frame.width).block
    }

    private func drawnSecret(_ screen: Screen) throws -> (texts: [UInt32], piece: UInt32) {
        screen.type.recorded = []
        defer { screen.type.recorded = nil }
        draw(screen, secret: "a1234", at: 1)
        let block = try block(screen)
        let piece = screen.type.piece(1..<3, units: 1..<3, of: block).id
        XCTAssertTrue(isKept(block.id) && isKept(piece))
        return (screen.type.recorded?.map(\.id) ?? [], piece)
    }

    func testNothingKeepsASecretThatTheHostTookBack() throws {
        for modifiers in ["", ".counter()", ".contentTransition(\"fade\")", ".contentTransition(\"stream\")", ".contentTransition(\"textMorph\")", ".shadow(radius: 4)",
                          ".glyphRange(0, 3)", ".alongPath(radius: 20)", ".roll(pending: waits, at: 0)"] {
            for gone in ["", "view", "text"] {
                let screen = try open(modifiers), secret = try drawnSecret(screen), name = "\(modifiers) gone: \(gone)"
                screen.show(["waits": .bool(false), "gone": .string(gone)])
                screen.frame(size, scale: 1, time: 2)
                draw(screen, secret: nil, at: 3)
                screen.frame(size, scale: 1, time: 6)
                XCTAssertEqual(secret.texts.filter(isKept).count, 0, name)
                XCTAssertFalse(isKept(secret.piece), name)
            }
        }
    }

    func testATextHiddenDuringItsTransitionLetsGoOfTheOldSecret() throws {
        for modifiers in [".counter()", ".contentTransition(\"fade\")", ".contentTransition(\"stream\")", ".contentTransition(\"textMorph\")"] {
            for next in [nil, "a1734"] {
                for gone in ["view", "text"] {
                    let screen = try open(modifiers), secret = try drawnSecret(screen)
                    draw(screen, secret: next, at: 2)
                    screen.show(["gone": .string(gone)])
                    for time in [2.05, 6] { screen.frame(size, scale: 1, time: time) }
                    XCTAssertEqual(secret.texts.filter(isKept).count, 0, "\(modifiers) to \(next ?? "nothing") gone: \(gone)")
                }
            }
        }
    }

    func testASecretDrawnOverNativeViewsRollsBeforeItIsForgotten() throws {
        for lifts in [false, true] {
            let child = try Screen(document: LoomCompiler.compile("VStack { Text(\"\").secretText(\"code\").counter()\(lifts ? "" : ".aboveNatives()").id(\"word\") }"), title: "", size: size, state: [:])
            let window = try Screen(document: LoomCompiler.compile("""
            ZStack(alignment: .topLeading) {
                Media("child").frame(width: 400, height: 200)
                Media("over").frame(width: 400, height: 200)
            }
            """), title: "", size: size, state: [:])
            window.embedded = { $0 == "child" ? child : nil }
            (window.raised, window.lifted) = lifts ? ([:], ["over": child]) : (["over": RaisedLayer(screen: child)], [:])
            (child.painter.holdsRaised, child.painter.holdsContent) = (!lifts, lifts)
            func draw(_ secret: String?, at time: Double) -> [UInt32] {
                child.setSecretText(secret, for: "code")
                window.frame(size, scale: 1, time: time)
                return child.privateBlocks
            }
            window.frame(size, scale: 1, time: 0)
            let old = draw("a1234", at: 1)
            XCTAssertFalse(old.filter(isKept).isEmpty, "lifts \(lifts)")
            let new = draw("a1734", at: 2)
            XCTAssertFalse(new.filter(isKept).isEmpty, "lifts \(lifts)")
            var word: Element?
            child.runtime.root.forEachDescendant { if $0.style.id == "word" { word = $0 } }
            XCTAssertEqual(child.rolling(try XCTUnwrap(word), at: 2.05), true, "lifts \(lifts)")
            for time in [2.05, 6, 6.1] { window.frame(size, scale: 1, time: time) }
            XCTAssertEqual(old.filter(isKept).count, 0, "lifts \(lifts)")
            _ = draw(nil, at: 7)
            for time in [7.05, 11, 11.1] { window.frame(size, scale: 1, time: time) }
            XCTAssertEqual(new.filter(isKept).count, 0, "lifts \(lifts)")
        }
    }

    func testAPlainTextLetsGoOfASecretBeforeTheNextFrame() throws {
        for modifiers in ["", ".shadow(radius: 4)", ".glyphRange(0, 3)"] {
            let screen = try open(modifiers), secret = try drawnSecret(screen)
            screen.setSecretText(nil, for: "code")
            XCTAssertEqual(secret.texts.filter(isKept).count, 0, modifiers)
            XCTAssertFalse(isKept(secret.piece), modifiers)
        }
    }

    func testAHiddenTextThatMovedToAnotherSecretLetsGoOfTheOldOne() throws {
        for modifiers in ["", ".counter()", ".contentTransition(\"fade\")", ".glyphRange(0, 3)"] {
            for gone in ["view", "text"] {
                let screen = try open(modifiers), secret = try drawnSecret(screen), name = "\(modifiers) gone: \(gone)"
                screen.show(["slot": .string("other"), "gone": .string(gone)])
                screen.frame(size, scale: 1, time: 2)
                draw(screen, secret: nil, at: 3)
                screen.frame(size, scale: 1, time: 6)
                XCTAssertEqual(secret.texts.filter(isKept).count, 0, name)
                XCTAssertFalse(isKept(secret.piece), name)
            }
        }
    }

    func testATextThatFadesAwayLetsGoOfASecretBeforeTheNextFrame() throws {
        let screen = try Screen(document: LoomCompiler.compile("""
        state on = true
        VStack { if on { Text("").secretText("code").id("word").transition("|fade/9/linear") } }
        """), title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        let secret = try drawnSecret(screen)
        screen.show(["on": .bool(false)])
        for time in [2.0, 3] { screen.frame(size, scale: 1, time: time) }
        XCTAssertFalse(secret.texts.filter(isKept).isEmpty)
        screen.setSecretText(nil, for: "code")
        XCTAssertEqual(secret.texts.filter(isKept).count, 0)
        XCTAssertFalse(isKept(secret.piece))
    }

    func testASecretKeepsOnlyThePiecesOfTheLastFrames() throws {
        let screen = try open("")
        draw(screen, secret: "a1234", at: 1)
        let block = try block(screen), old = screen.type.piece(0..<1, units: 0..<1, of: block).id
        XCTAssertTrue(isKept(old))
        for time in 2..<6 { screen.frame(size, scale: 1, time: Double(time)) }
        let new = screen.type.piece(0..<2, units: 0..<2, of: block).id
        XCTAssertFalse(isKept(old))
        XCTAssertTrue(isKept(block.id) && isKept(new))
    }

    func testTheWordBreaksOfASecretAreForgotten() throws {
        let screen = try open("")
        XCTAssertEqual(HostTextShaper.breaks(in: "abandon ability"), [8, 15])
        draw(screen, secret: "abandon ability", at: 1)
        XCTAssertEqual(loom_text_break(0), 0)
    }
}

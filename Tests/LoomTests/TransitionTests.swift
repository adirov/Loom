import LoomCompiler
import XCTest
@testable import LoomCore

final class TransitionTests: XCTestCase {
    private func side(_ text: Substring) -> LoomTransition.Side { LoomTransition.Side(text) }

    func testTheBarSplitsTheEnterAndExitSides() {
        let both = LoomTransition("grow|shrink")
        XCTAssertEqual(both.enter, side("grow"))
        XCTAssertEqual(both.exit, side("shrink"))
        XCTAssertTrue(both.hasExit)
        XCTAssertEqual(LoomTransition("|fade").enter, side(""))
        XCTAssertEqual(LoomTransition("|fade").exit, side("fade"))
        XCTAssertEqual(LoomTransition("fade|shrink|grow").exit, side("shrink|grow"))
    }

    func testATransitionWithoutExitTextHasNoExit() {
        for text in ["", "fade", "|", "fade|", "none/0.2", "none|"] {
            XCTAssertNil(LoomTransition(text).exit, text)
            XCTAssertFalse(LoomTransition(text).hasExit, text)
        }
    }

    func testOnlyABareNoneIsImmediate() {
        let none = LoomTransition("none")
        XCTAssertEqual(none.enter.name, "none")
        XCTAssertEqual(none.exit?.isImmediate, true)
        XCTAssertEqual(LoomTransition("fade|none").exit?.isImmediate, true)
        for text: Substring in ["none/0.2", "none@1", "none+blur4", "None", "", "fade"] {
            XCTAssertFalse(side(text).isImmediate, String(text))
        }
        XCTAssertEqual(side("none/0.2+blur4").name, "none")
    }

    func testNoneOnAParentWithoutALayerStopsAnEntranceWithoutAName() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            ZStack { Text("a") Text("b").transition("pop") }
            ZStack { Text("c") }.background("#ff0000")
            Text("d").transition("none")
        }.transition("none")
        """))
        var sides: [String: Substring] = [:]
        runtime.root.forEachDescendant {
            if $0.kind == .text { sides[$0.style.text] = LoomTransition.entering($0, holdsLayer: \.needsLayer)?.name ?? "none" }
        }
        XCTAssertEqual(sides, ["a": "none", "b": "pop", "c": "", "d": "none"])
    }

    func testTheNameEndsAtTheFirstSeparator() {
        for text: Substring in ["grow", "grow@0.5", "grow/0.2", "grow+x4", "grow@", "grow/", "grow+", "grow@0.5/0.2/spring+blur6+y4"] {
            XCTAssertEqual(side(text).name, "grow", String(text))
        }
        for text: Substring in ["", "@0.5", "/0.2", "+x4"] {
            XCTAssertEqual(side(text).name, "", String(text))
        }
        XCTAssertEqual(side(" fade ").name, " fade ")
        XCTAssertEqual(side("unknown").name, "unknown")
    }

    func testASideReadsAllItsPartsTogether() {
        let all = side("springShrink@0.5/0.3/easeOut+blur4/0.1+x-8+below+lift")
        XCTAssertEqual(all.name, "springShrink")
        XCTAssertEqual(all.scale, 0.5)
        XCTAssertEqual(all.duration, 0.3)
        XCTAssertEqual(all.curve, .easeOut)
        XCTAssertEqual(all.blurRadius, 4)
        XCTAssertEqual(all.blurDuration, 0.1)
        XCTAssertEqual(all.offset, CGPoint(x: -8, y: 0))
        XCTAssertTrue(all.sinksBelowSiblings)
        XCTAssertTrue(all.lifts)
    }

    func testTheScale() {
        XCTAssertEqual(side("grow@0.9/0.2/easeOut").scale, 0.9)
        XCTAssertEqual(side("slideTop@-40").scale, -40)
        XCTAssertEqual(side("grow@1e2").scale, 100)
        XCTAssertEqual(side("grow@inf").scale, .infinity)
        for text: Substring in ["grow", "grow@", "grow@x", "grow@ 0.5", "grow@0.5@2", "grow/0.2@0.5", "grow+@0.5"] {
            XCTAssertNil(side(text).scale, String(text))
        }
    }

    func testTheDuration() {
        XCTAssertEqual(side("fade/0.25").duration, 0.25)
        XCTAssertEqual(side("fade/0.3/bogus").duration, 0.3)
        XCTAssertEqual(side("fade/0.3/").duration, 0.3)
        XCTAssertEqual(side("fade/0.4+blur6/0.15").duration, 0.4)
        XCTAssertEqual(side("fade/-1").duration, -1)
        XCTAssertEqual(side("fade/0").duration, 0)
        XCTAssertEqual(side("fade/inf").duration, .infinity)
        for text: Substring in ["fade", "fade/", "fade/x", "fade//easeIn", "fade/ 0.2", "fade/0.2@3", "fade/easeIn", "fade+blur6/0.15"] {
            XCTAssertNil(side(text).duration, String(text))
        }
    }

    func testTheCurve() {
        let curves: [(Substring, LoomTransition.Side.Curve)] = [
            ("linear", .linear), ("easeIn", .easeIn), ("easeOut", .easeOut),
            ("easeOutCirc", .easeOutCirc), ("easeInOut", .easeInOut), ("spring", .spring),
        ]
        for (name, curve) in curves {
            XCTAssertEqual(side("fade/0.3/" + name).curve, curve)
        }
        XCTAssertEqual(side("fade/0.4/easeIn+blur6").curve, .easeIn)
        XCTAssertEqual(side("fade//easeIn").curve, .easeIn)
        XCTAssertEqual(side("fade/x/spring").curve, .spring)
        for text: Substring in ["fade", "fade/0.3", "fade/0.3/", "fade/0.3/bogus", "fade/0.3/Linear", "fade/0.3/easeIn/x", "fade/easeIn", "fade/0.4+blur6/0.15", "fade+x4/0.3/easeIn"] {
            XCTAssertNil(side(text).curve, String(text))
        }
    }

    func testTheOffset() {
        XCTAssertEqual(side("springGrow@0.01+x-120+y8").offset, CGPoint(x: -120, y: 8))
        XCTAssertEqual(side("fade/0.2/easeOut+blur6+y-4").offset, CGPoint(x: 0, y: -4))
        XCTAssertEqual(side("fade+x0").offset, .zero)
        XCTAssertEqual(side("fade+x4+x6").offset, CGPoint(x: 6, y: 0))
        XCTAssertEqual(side("fade+x4+xbad+xinf+xnan").offset, CGPoint(x: 4, y: 0))
        XCTAssertEqual(side("fade++x4+").offset, CGPoint(x: 4, y: 0))
        XCTAssertEqual(side("fade+x1e9+y-1e9").offset, CGPoint(x: 100_000, y: -100_000))
        for text: Substring in ["fade", "fade+", "fade+x", "fade+x 4", "fade+X4", "fade+z4", "fade+4", "fade+blur6", "fade/x4", "fadex4"] {
            XCTAssertNil(side(text).offset, String(text))
        }
    }

    func testTheBlur() {
        XCTAssertEqual(side("fade+blur6").blurRadius, 6)
        XCTAssertNil(side("fade+blur6").blurDuration)
        XCTAssertEqual(side("fade+x4+blur6/0.15").blurRadius, 6)
        XCTAssertEqual(side("fade+x4+blur6/0.15").blurDuration, 0.15)
        XCTAssertEqual(side("fade+blur-6/-1").blurRadius, 0)
        XCTAssertEqual(side("fade+blur-6/-1").blurDuration, 0)
        XCTAssertEqual(side("fade+blur6/x").blurRadius, 6)
        XCTAssertNil(side("fade+blur6/x").blurDuration)
        XCTAssertNil(side("fade+blur6/0.1/2").blurDuration)
        XCTAssertNil(side("fade+blur/0.2").blurRadius)
        XCTAssertEqual(side("fade+blur/0.2").blurDuration, 0.2)
        for text: Substring in ["fade", "blur6", "fade+blur", "fade+blurry", "fade+Blur6", "fade+ blur6"] {
            XCTAssertNil(side(text).blurRadius, String(text))
            XCTAssertNil(side(text).blurDuration, String(text))
        }
    }

    func testTheLastBlurWinsAndKeepsAnEarlierDuration() {
        XCTAssertEqual(side("fade+blur6/0.2+blur8").blurRadius, 8)
        XCTAssertEqual(side("fade+blur6/0.2+blur8").blurDuration, 0.2)
        XCTAssertNil(side("fade+blur6+blurx").blurRadius)
        XCTAssertNil(side("fade+blur6/0.2+blur8/x").blurDuration)
    }

    func testBelowSinksTheViewAndLiftLiftsIt() {
        XCTAssertTrue(side("fade/0.2/easeOut+below").sinksBelowSiblings)
        XCTAssertTrue(side("fade+blur4++below+x2").sinksBelowSiblings)
        for text: Substring in ["fade", "below", "fade/below", "fade+blur4", "fade+belowx", "fade+Below", "fade+ below"] {
            XCTAssertFalse(side(text).sinksBelowSiblings, String(text))
        }
        for text: Substring in ["fade+blur4+lift", "fade+lift+blur4", "fade+lifted"] {
            XCTAssertTrue(side(text).lifts, String(text))
        }
        for text: Substring in ["fade", "lift", "fade/lift", "fade+blur4", "fade+ lift", "fade+uplift"] {
            XCTAssertFalse(side(text).lifts, String(text))
        }
    }
}

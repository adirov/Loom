@testable import LoomCore
import XCTest

final class SideRulesTests: XCTestCase {
    private let size = CGSize(width: 40, height: 30)
    private let own = LoomCurve(kind: .timing("easeIn"), duration: 0.7, delay: 0.1)

    private func side(_ text: Substring) -> LoomTransition.Side { LoomTransition.Side(text) }

    func testASideEntersByItsSlideAndItsOffset() {
        let cases: [(text: Substring, shifts: [LoomSideShift])] = [
            ("fade", []),
            ("fade+x0+y0", []),
            ("slideRight", [LoomSideShift(offset: CGPoint(x: 40, y: 0), motion: .timed(0.3, .side))]),
            ("slideTopFade@12", [LoomSideShift(offset: CGPoint(x: 0, y: -12), motion: .timed(0.3, .side))]),
            ("slideLeft/0.4/spring", [LoomSideShift(offset: CGPoint(x: -40, y: 0), motion: .spring(.soft, seconds: 0.3))]),
            ("fade+x5+y-7", [LoomSideShift(offset: CGPoint(x: 5, y: -7), motion: .curve(own))]),
            ("fade/0.4+y6", [LoomSideShift(offset: CGPoint(x: 0, y: 6), motion: .timed(0.3, .side))]),
            ("fade//spring+y6", [LoomSideShift(offset: CGPoint(x: 0, y: 6), motion: .spring(.soft, seconds: 0.3))]),
            ("slideBottom+x5", [LoomSideShift(offset: CGPoint(x: 0, y: 30), motion: .timed(0.3, .side)), LoomSideShift(offset: CGPoint(x: 5, y: 0), motion: .curve(own))])
        ]
        for (text, shifts) in cases {
            XCTAssertEqual(LoomSideShift.entering(side(text), size: size, duration: 0.3, curve: own), shifts, String(text))
        }
        XCTAssertEqual(LoomSideShift.entering(side("fade+y6"), size: size, duration: 0.3, curve: nil), [LoomSideShift(offset: CGPoint(x: 0, y: 6), motion: .timed(0.3, .side))])
    }

    func testASideLeavesByItsSlideOrElseItsOffset() {
        let cases: [(text: Substring, shift: LoomSideShift?)] = [
            ("fade", nil),
            ("fade+x0", nil),
            ("slideRight+x5", LoomSideShift(offset: CGPoint(x: 40, y: 0), motion: .timed(0.3, .side))),
            ("slideBottomFade@9/0.4/spring", LoomSideShift(offset: CGPoint(x: 0, y: 9), motion: .spring(.soft, seconds: 0.3))),
            ("fade+x5+y-7", LoomSideShift(offset: CGPoint(x: 5, y: -7), motion: .timed(0.3, .side))),
            ("fade/0.4/spring+y6", LoomSideShift(offset: CGPoint(x: 0, y: 6), motion: .timed(0.3, .side)))
        ]
        for (text, shift) in cases { XCTAssertEqual(LoomSideShift.leaving(side(text), size: size, duration: 0.3), shift, String(text)) }
    }

    func testASlideFadesOnlyWhenItsNameSaysSo() {
        for (text, motion) in [("slideRight", nil), ("slideRightFade", .timed(0.3, .side)), ("slideRightFade/0.4/spring", .timed(0.3, .out))] as [(Substring, LoomEntranceTrack.Motion?)] {
            let entering = LoomEntranceTrack.tracks(side(text), duration: 0.3, curve: own, animation: 0.3, outside: 0)
            XCTAssertEqual(entering, motion.map { [LoomEntranceTrack(property: .opacity, from: 0, to: nil, motion: $0)] } ?? [], String(text))
            let leaving = LoomEntranceTrack.leaving(side(text), duration: 0.3, opacity: 0.4)
            XCTAssertEqual(leaving, motion.map { [LoomEntranceTrack(property: .opacity, from: 0.4, to: 0, motion: $0)] } ?? [], String(text))
        }
    }

    func testAMotionOfASideLastsAsLongAsTheSide() {
        XCTAssertEqual(LoomEntranceTrack.Motion.side(side("fade/0.4/spring"), seconds: 0), .spring(.soft, seconds: 0.001))
        XCTAssertEqual(LoomEntranceTrack.Motion.side(side("fade/0.4/easeIn"), seconds: 0), .timed(0, .side))
    }

    func testARemovedViewPlaysTheNearestExitUpToItsRoot() {
        let root = Element(node: 0, kind: .zstack), parent = Element(node: 1, kind: .zstack), child = Element(node: 2, kind: .rect)
        (child.parent, parent.parent) = (parent, root)
        func plays(_ transitions: [String], root top: Element, ownFade: LoomCurve? = nil, animation: Double = 0) -> String {
            for (element, transition) in zip([root, parent, child], transitions) { element.updateStyle { $0.transition = transition } }
            switch LoomExit(child, root: top, ownFade: ownFade, animation: animation) {
            case let .transition(side, owner)?: return "\(side.name)\(side.isImmediate ? " at once" : "") of \(owner.node)"
            case let .own(curve)?: return "own \(curve.duration)"
            case let .timed(seconds)?: return "timed \(seconds)"
            case nil: return "nothing"
            }
        }
        XCTAssertEqual(plays(["fade|shrink", "", ""], root: root, ownFade: own, animation: 1), "shrink of 0")
        XCTAssertEqual(plays(["fade|shrink", "|fade", "pop"], root: root), "fade of 1")
        XCTAssertEqual(plays(["fade|shrink", "|fade", "pop|slideLeft"], root: root), "slideLeft of 2")
        XCTAssertEqual(plays(["fade|shrink", "none", ""], root: root, animation: 1), "none at once of 1")
        XCTAssertEqual(plays(["fade|shrink", "", ""], root: parent, ownFade: own, animation: 1), "own 0.7")
        XCTAssertEqual(plays(["fade|shrink", "fade|", "|"], root: parent, animation: 1), "timed 1.0")
        XCTAssertEqual(plays(["fade|shrink", "pop", "fade"], root: parent), "nothing")
    }

    func testATransitionIsReadByItsSigns() {
        for text in ["fädé|shrink", "🙂|shrink@0.5/0.2/easeIn+blur4/0.3+below+x3", "|shrink|grow"] {
            XCTAssertTrue(LoomTransition(text).hasExit, text)
        }
        let exit = LoomTransition("🙂é/0.4|né🙂@0.5/0.2/easeIn+blur4/0.3+below+x3").exit
        XCTAssertEqual(exit?.name, "né🙂")
        XCTAssertEqual(exit?.scale, 0.5)
        XCTAssertEqual(exit?.duration, 0.2)
        XCTAssertEqual(exit?.curve, .easeIn)
        XCTAssertEqual(exit?.blurRadius, 4)
        XCTAssertEqual(exit?.blurDuration, 0.3)
        XCTAssertEqual(exit?.sinksBelowSiblings, true)
        XCTAssertEqual(exit?.offset, CGPoint(x: 3, y: 0))
    }
}

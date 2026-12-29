import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class DocumentModalLifecycleTests: XCTestCase {
    private typealias Modal = LoomDocumentModal

    private func presentationEvents(_ traits: Modal.Traits, animated: Bool, overlay: Bool = false,
                                    passive: Bool = false, morphs: Bool = false, reduced: Bool = false) -> [String] {
        let presentation = Modal.Presentation(.bottomToCenter, traits: traits, animated: animated, reduced: reduced,
                                              overlay: overlay, layerDuration: nil, hasSource: true, hasRegion: false)
        var events: [String] = []
        let bounds = CGRect(x: 0, y: 0, width: 360, height: 240)
        func standalone() { events.append("standalone") }
        func root() -> LoomRecord {
            events.append("root")
            return Modal.root(bounds, inset: 4, fullScreen: traits.fullScreen, initial: .zero)
        }
        func frame() -> CGRect {
            events.append("frame")
            return bounds
        }
        presentation.prepare(standalone: standalone, root: root(), willAppear: { events.append("willAppear") }) { layout in
            XCTAssertEqual(layout.frame("rect"), bounds.insetBy(dx: 4, dy: 4))
            events.append("apply")
        } measure: {
            events.append("measure")
        }
        events.append("attach")
        presentation.reveal(standalone: standalone, passive: passive, focusController: {
            events.append($0 ? "focus" : "clear")
        }, didAppear: {
            XCTAssertFalse($0)
            events.append("didAppear")
        }, background: { events.append("reveal") }, morphs: morphs, frame: frame()) { body in
            guard case let .list(moves) = body else { return XCTFail("Missing entrance motion") }
            events.append(moves.isEmpty ? "empty" : "motion")
        }
        return events
    }

    func testStandaloneContentAppearsOnTheRequestedSideOfTheBackground() {
        var traits = Modal.Traits()
        traits.contentBelow = true
        traits.dynamicSize = true
        XCTAssertEqual(presentationEvents(traits, animated: false),
                       ["standalone", "root", "willAppear", "apply", "measure", "attach", "focus", "didAppear", "reveal"])
        traits.focus = false
        XCTAssertEqual(presentationEvents(traits, animated: false, overlay: true),
                       ["root", "willAppear", "apply", "measure", "attach", "standalone", "clear", "didAppear", "reveal"])
    }

    func testPassivePreviewPreservesFocusAndAnAnimatedEntranceReadsTheRevealedFrame() {
        var traits = Modal.Traits()
        let events = ["root", "willAppear", "apply", "attach"]
        XCTAssertEqual(presentationEvents(traits, animated: true, passive: true), events + ["reveal", "frame", "motion"])
        traits.focus = false
        XCTAssertEqual(presentationEvents(traits, animated: false, passive: true), events + ["didAppear", "reveal"])
        traits.focus = nil
        XCTAssertEqual(presentationEvents(traits, animated: true, morphs: true), events + ["reveal", "frame", "empty"])
        XCTAssertEqual(presentationEvents(traits, animated: true, reduced: true), events + ["reveal", "frame", "empty"])
    }

    func testFocusUsesPreviewStateAfterShowingStandaloneContent() {
        var traits = Modal.Traits()
        traits.contentBelow = true
        let presentation = Modal.Presentation(.bottomToCenter, traits: traits, animated: false, reduced: false,
                                              overlay: true, layerDuration: nil, hasSource: false, hasRegion: false)
        var passive = false
        presentation.reveal(standalone: { passive = true }, passive: passive, focusController: { _ in
            XCTFail("Showing a passive preview must preserve the first responder")
        }, didAppear: { _ in }, background: {}, morphs: false, frame: .zero) { _ in
            XCTFail("Unexpected motion")
        }
        XCTAssertTrue(passive)
    }

    func testLayerDurationDisablesMorphOnBothPresentationAndDismissal() throws {
        let traits = Modal.Traits()
        let presentation = Modal.Presentation(.bottomToCenter, traits: traits, animated: true, reduced: false,
                                              overlay: false, layerDuration: 250, hasSource: true, hasRegion: true)
        let layer = try XCTUnwrap(presentation.plan["layer"]?.asDouble)
        XCTAssertEqual(layer, 0.25)
        for key in ["ordinary", "source", "region"] { XCTAssertEqual(presentation.plan[key], .bool(false)) }
        var isClosing = false
        let closing = try XCTUnwrap(Modal.Closing(.common, isClosing: &isClosing))
        let landing = closing.landing(traits: traits, animated: true, reduced: false, layerMotion: layer, hasSource: true, hasRegion: true)
        for key in ["stored", "source", "region"] { XCTAssertEqual(landing[key], .bool(false)) }
    }

    func testDismissalClaimsTheModalBeforeCancellationAndNotifiesOnce() throws {
        var isClosing = false
        var events: [String] = []
        let readiness = DocumentModalReadiness()
        readiness.start { ready in
            return {
                events.append("cancel")
                XCTAssertNil(Modal.Closing(.noMorph, isClosing: &isClosing))
                ready()
            }
        } present: {
            XCTFail("Readiness during cancellation must not show the modal")
        }
        let closing = try XCTUnwrap(Modal.Closing(.common, isClosing: &isClosing))
        var passive = true
        closing.begin(readiness: readiness, unbind: {
            events.append("unbind")
            passive = false
        }, passive: passive, bindClosingPress: { events.append("closingPress") },
           willDisappear: { events.append("willDisappear") }, unregister: { animated in
            XCTAssertTrue(animated)
            events.append("unregister")
        }, before: {
            events.append("before")
            XCTAssertNil(Modal.Closing(.noneDelayed(duration: 0), isClosing: &isClosing))
        })
        XCTAssertEqual(events, ["cancel", "unbind", "closingPress", "willDisappear", "unregister", "before"])
        XCTAssertNil(Modal.Closing(.common, isClosing: &isClosing))
        let landing = closing.landing(traits: .init(), animated: true, reduced: false, layerMotion: nil, hasSource: true, hasRegion: false)
        XCTAssertEqual(landing["stored"], .bool(true))
    }

    func testDelayedPreviewSkipsClosingPressAndUnregistersWithoutAnimation() throws {
        for duration in [CGFloat.zero, 0.25] {
            var isClosing = false
            var events: [String] = []
            let closing = try XCTUnwrap(Modal.Closing(.noneDelayed(duration: duration), isClosing: &isClosing))
            closing.begin(readiness: DocumentModalReadiness(), unbind: { events.append("unbind") }, passive: true,
                          bindClosingPress: { XCTFail("A preview must not intercept presses") },
                          willDisappear: { events.append("willDisappear") }, unregister: { animated in
                XCTAssertFalse(animated)
                events.append("unregister")
            }, before: { events.append("before") })
            XCTAssertEqual(events, ["unbind", "willDisappear", "unregister", "before"])
            let landing = closing.landing(traits: .init(), animated: true, reduced: false, layerMotion: nil, hasSource: true, hasRegion: false)
            XCTAssertEqual(landing["stored"], .bool(false))
            var delays: [CGFloat] = []
            closing.finish(layerMotion: 0.1, delayed: { delays.append($0) }, animate: { _ in XCTFail() },
                           flyView: { _, _ in XCTFail() }, flyLayer: { _, _, _, _ in XCTFail() })
            XCTAssertEqual(delays, [duration])
        }
    }

    func testResizeValuesAndShouldRelayoutContent() {
        let merged = LoomDocumentModal.resizeValues(
            ["title": .string("Info"), "requested": .list([.double(1), .double(1)])],
            size: CGSize(width: 320, height: 240)
        )
        XCTAssertEqual(merged["title"], .string("Info"))
        XCTAssertEqual(merged["requested"], .list([.double(320), .double(240)]))

        var evaluated = false
        let size = CGSize(width: 320, height: 240)
        let other = CGSize(width: 360, height: 240)
        XCTAssertTrue(LoomDocumentModal.shouldRelayoutContent(before: size, page: other, contentSize: { evaluated = true; return other }(), resizing: false))
        XCTAssertFalse(evaluated)
        XCTAssertFalse(LoomDocumentModal.shouldRelayoutContent(before: size, page: size, contentSize: { evaluated = true; return other }(), resizing: false))
        XCTAssertFalse(evaluated)
        XCTAssertFalse(LoomDocumentModal.shouldRelayoutContent(before: size, page: size, contentSize: { evaluated = true; return size }(), resizing: true))
        XCTAssertTrue(evaluated)
        XCTAssertTrue(LoomDocumentModal.shouldRelayoutContent(before: size, page: size, contentSize: other, resizing: true))
    }

    func testMorphBorderAndInteractionContentAnchorValidity() {
        XCTAssertEqual(LoomDocumentModal.morphBorder(borderWidth: 1.5, alpha: 0.25), 1.5)
        XCTAssertNil(LoomDocumentModal.morphBorder(borderWidth: 0, alpha: 0.25))
        XCTAssertNil(LoomDocumentModal.morphBorder(borderWidth: -1, alpha: 0.25))
        XCTAssertNil(LoomDocumentModal.morphBorder(borderWidth: 1, alpha: 0))
        XCTAssertNil(LoomDocumentModal.morphBorder(borderWidth: 1, alpha: -0.1))
        XCTAssertNil(LoomDocumentModal.morphBorder(borderWidth: .nan, alpha: 1))

        XCTAssertTrue(InteractionContentAnchor.isValid(CGRect(x: 10, y: 20, width: 30, height: 40)))
        XCTAssertTrue(InteractionContentAnchor.isValid(CGRect(x: -10, y: -20, width: 30, height: 40)))
        XCTAssertFalse(InteractionContentAnchor.isValid(.zero))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: 0, width: 0, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: 0, width: 10, height: 0)))
        XCTAssertFalse(InteractionContentAnchor.isValid(.null))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: CGFloat.nan, y: 0, width: 10, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: CGFloat.nan, width: 10, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: -CGFloat.infinity, y: 0, width: 10, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: CGFloat.infinity, width: 10, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: 0, width: CGFloat.infinity, height: 10)))
        XCTAssertFalse(InteractionContentAnchor.isValid(CGRect(x: 0, y: 0, width: 10, height: -CGFloat.infinity)))
    }
}

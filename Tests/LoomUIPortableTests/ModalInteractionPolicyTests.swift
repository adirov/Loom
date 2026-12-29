import XCTest
@testable import LoomUI

final class ModalInteractionPolicyTests: XCTestCase {
    func testPassiveNormalization() {
        let result = ModalInteractionPolicy.normalizedPresentation(visualEffect: true, contentBelow: true, redirectsMouse: true, preserveFocus: true)
        XCTAssertFalse(result.visualEffect)
        XCTAssertFalse(result.contentBelow)
        XCTAssertFalse(result.redirectsMouse)
        XCTAssertFalse(result.releasesPointerLock)
        let active = ModalInteractionPolicy.normalizedPresentation(visualEffect: true, contentBelow: true, redirectsMouse: true, preserveFocus: false)
        XCTAssertTrue(active.visualEffect)
        XCTAssertTrue(active.contentBelow)
        XCTAssertTrue(active.redirectsMouse)
        XCTAssertTrue(active.releasesPointerLock)
    }

    func testInteractionRules() {
        XCTAssertTrue(ModalInteractionPolicy.passive(preserveFocus: true))
        XCTAssertFalse(ModalInteractionPolicy.passive(preserveFocus: false))
        XCTAssertTrue(ModalInteractionPolicy.blocksScroll(redirectsMouse: false))
        XCTAssertFalse(ModalInteractionPolicy.blocksScroll(redirectsMouse: true))
        XCTAssertTrue(ModalInteractionPolicy.blocksInput(isClosing: false, preserveFocus: false))
        XCTAssertFalse(ModalInteractionPolicy.blocksInput(isClosing: true, preserveFocus: false))
        XCTAssertFalse(ModalInteractionPolicy.blocksInput(isClosing: false, preserveFocus: true))
    }

    func testBranches() {
        XCTAssertEqual(ModalInteractionPolicy.centerBranch(fullScreen: true, contentBelow: false, hasSheet: false, hasAnchor: false), .fullScreen)
        XCTAssertEqual(ModalInteractionPolicy.centerBranch(fullScreen: false, contentBelow: false, hasSheet: true, hasAnchor: false), .anchored)
        XCTAssertEqual(ModalInteractionPolicy.centerBranch(fullScreen: false, contentBelow: true, hasSheet: true, hasAnchor: true), .centered)
        XCTAssertEqual(ModalInteractionPolicy.centerBranch(fullScreen: false, contentBelow: false, hasSheet: false, hasAnchor: false), .centered)
        XCTAssertTrue(ModalInteractionPolicy.resizeBranch(hasAnchor: true))
        XCTAssertFalse(ModalInteractionPolicy.resizeBranch(hasAnchor: false))
    }

    func testEventBindingEarlyExit() {
        let bound = ModalInteractionPolicy.eventBindingPlan(inputBound: true, hasOverlayPresentation: false, hasWindow: true, passive: false, redirectsMouse: false, anchored: false)
        XCTAssertFalse(bound.installWindowCloseObserver)
        XCTAssertFalse(bound.tryWindowEscapeHandler)
        XCTAssertNil(bound.localMonitorMask)
    }

    func testEventBindingBranches() {
        let passive = ModalInteractionPolicy.eventBindingPlan(inputBound: false, hasOverlayPresentation: true, hasWindow: true, passive: true, redirectsMouse: false, anchored: false)
        XCTAssertFalse(passive.installWindowCloseObserver)
        XCTAssertFalse(passive.tryWindowEscapeHandler)
        XCTAssertNil(passive.localMonitorMask)
        let window = ModalInteractionPolicy.eventBindingPlan(inputBound: false, hasOverlayPresentation: false, hasWindow: true, passive: false, redirectsMouse: false, anchored: false)
        XCTAssertTrue(window.installWindowCloseObserver)
        XCTAssertTrue(window.tryWindowEscapeHandler)
        XCTAssertEqual(window.localMonitorMask, .keyDown)
        let redirect = ModalInteractionPolicy.eventBindingPlan(inputBound: false, hasOverlayPresentation: false, hasWindow: true, passive: false, redirectsMouse: true, anchored: false)
        XCTAssertTrue(redirect.installWindowCloseObserver)
        XCTAssertFalse(redirect.tryWindowEscapeHandler)
        XCTAssertEqual(redirect.localMonitorMask, .keyDownAndLeftMouseDown)
        let anchored = ModalInteractionPolicy.eventBindingPlan(inputBound: false, hasOverlayPresentation: false, hasWindow: true, passive: false, redirectsMouse: false, anchored: true)
        XCTAssertFalse(anchored.tryWindowEscapeHandler)
        XCTAssertEqual(anchored.localMonitorMask, .keyDown)
        let noWindow = ModalInteractionPolicy.eventBindingPlan(inputBound: false, hasOverlayPresentation: false, hasWindow: false, passive: false, redirectsMouse: false, anchored: false)
        XCTAssertFalse(noWindow.installWindowCloseObserver)
        XCTAssertFalse(noWindow.tryWindowEscapeHandler)
        XCTAssertEqual(noWindow.localMonitorMask, .keyDown)
    }

    func testFooterAndCloseRules() {
        XCTAssertEqual(ModalInteractionPolicy.footerHeight(contentBelow: false, isClosing: false, height: -2, sameAsContent: false, isSameOrDetached: true), 0)
        XCTAssertNil(ModalInteractionPolicy.footerHeight(contentBelow: true, isClosing: false, height: 2, sameAsContent: false, isSameOrDetached: true))
        XCTAssertTrue(ModalInteractionPolicy.canStartClose(isClosing: false))
        XCTAssertFalse(ModalInteractionPolicy.canStartClose(isClosing: true))
        XCTAssertTrue(ModalInteractionPolicy.shouldTryCloseMorph(isCommon: true))
        XCTAssertFalse(ModalInteractionPolicy.shouldTryCloseMorph(isCommon: false))
        XCTAssertTrue(ModalInteractionPolicy.shouldDelayCloseFinish(duration: 0.2))
        XCTAssertFalse(ModalInteractionPolicy.shouldDelayCloseFinish(duration: 0))
    }
}

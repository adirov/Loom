@testable import LoomCore
import XCTest

final class RowSwipeTests: XCTestCase {
    private typealias Option = LoomSwipeOptionFields

    private func fields(_ id: String, _ extra: [String: Value] = [:]) -> Value {
        .record(LoomRecord(extra.merging(["id": .string(id)]) { $1 }))
    }

    private func option(_ id: String, _ extra: [String: Value] = [:]) throws -> Option {
        try XCTUnwrap(Option(fields(id, extra)))
    }

    private func lists(leading: [Value] = [], trailing: [Value] = []) -> LoomSwipeOptionLists {
        LoomSwipeOptionLists(LoomRecord(["leading": .list(leading), "trailing": .list(trailing)]))
    }

    private func layout(_ count: Int, direction: CGFloat = -1) -> LoomSwipeLayout {
        let buttons = (0..<count).map { _ in LoomSwipeLayout.Button(titleSize: CGSize(width: 40, height: 14), icon: nil) }
        let metrics = LoomSwipeMetrics.fitting(height: 50, buttons: buttons, pills: false, titleLineHeight: 14)
        return LoomSwipeLayout(metrics: metrics, buttons: buttons, direction: direction, size: CGSize(width: 300, height: 50), scale: 2)
    }

    private func element(id: String = "row", disabled: Bool = false, onReveal: Int32? = 7, reveal: Value? = nil) -> Element {
        let element = Element(node: 0, kind: .rect)
        let baseReveal: Value = .record(LoomRecord(["trailing": .list([fields("pin")])]))
        element.updateStyle {
            $0.id = id
            $0.disabled = disabled
            $0.onReveal = onReveal
            $0.reveal = reveal ?? baseReveal
        }
        return element
    }

    private func makeSwipe(_ element: Element, lists: LoomSwipeOptionLists? = nil, options: [Option]? = nil, direction: CGFloat = -1) -> LoomRowSwipe<Option> {
        let optionLists = lists ?? self.lists(trailing: [fields("pin")])
        let chosen = options ?? optionLists.options(direction: direction, rightToLeft: false)
        return LoomRowSwipe<Option>(element: element, rowSize: CGSize(width: 300, height: 50), options: chosen, layout: layout(chosen.count, direction: direction), lists: optionLists, direction: direction, time: 10)
    }

    func testRowFieldsNeedAnEnabledRowWithARevealAction() {
        let reveal = Value.record(LoomRecord(["trailing": .list([fields("pin")])]))
        XCTAssertEqual(element(reveal: reveal).swipeFields?["trailing"], .list([fields("pin")]))
        XCTAssertNotNil(element(reveal: .record(LoomRecord())).swipeFields)
        XCTAssertNil(element(disabled: true, reveal: reveal).swipeFields)
        XCTAssertNil(element(onReveal: nil, reveal: reveal).swipeFields)
        XCTAssertNil(element(reveal: .string("pin")).swipeFields)
        XCTAssertNil(element(reveal: .null).swipeFields)
    }

    func testPrimaryActionFollowsDirectionAndDestructiveChangesParameters() throws {
        let pin = try option("pin")
        let delete = try option("delete", ["destructive": .bool(true)])
        let optionLists = lists(leading: [fields("pin")], trailing: [fields("delete", ["destructive": .bool(true)])])
        let row = element()
        let right = makeSwipe(row, lists: optionLists, direction: 1)
        XCTAssertEqual(right.primary, pin)
        right.configure(animated: false)
        XCTAssertFalse(right.motion.parameters.isDestructive)
        let left = makeSwipe(row, lists: optionLists, direction: -1)
        XCTAssertEqual(left.primary, delete)
        left.configure(animated: false)
        XCTAssertTrue(left.motion.parameters.isDestructive)
    }

    func testABeginStartsAFreshGestureAndDeliveryBlocksReuse() throws {
        let update = try option("save", ["closeOnUpdate": .bool(true)])
        let fill = try option("archive", ["fill": .bool(true)])
        let row = element()
        let swipe = makeSwipe(row)
        withExtendedLifetime(row) {
            swipe.configure(animated: false)
            swipe.pressed = 2
            swipe.tracking = false
            swipe.begin()
            XCTAssertTrue(swipe.tracking)
            XCTAssertNil(swipe.pressed)
            XCTAssertFalse(swipe.delivered)
            XCTAssertFalse(swipe.delivering)
            XCTAssertEqual(swipe.resume(toward: -1, at: 11), .continues)
            XCTAssertEqual(swipe.deliver(update), .update)
            XCTAssertTrue(swipe.delivered)
            XCTAssertTrue(swipe.delivering)
            XCTAssertEqual(swipe.resume(toward: -1, at: 11), .refused)
            swipe.finishDelivery()
            XCTAssertFalse(swipe.delivering)
            XCTAssertTrue(swipe.run.awaitsUpdate)
            XCTAssertEqual(swipe.resume(toward: -1, at: 11), .refused)
            swipe.close(at: 12, animated: false)
            XCTAssertFalse(swipe.run.awaitsUpdate)
            XCTAssertEqual(swipe.resume(toward: -1, at: 13), .continues)
            swipe.begin()
            XCTAssertFalse(swipe.delivered)
            XCTAssertTrue(swipe.tracking)
            XCTAssertEqual(swipe.deliver(fill), .fill)
            XCTAssertFalse(swipe.tracking)
            XCTAssertFalse(swipe.refills)
            swipe.finishDelivery()
            swipe.run.fill(300, at: 14, animated: true)
            XCTAssertTrue(swipe.run.isFilling)
            XCTAssertEqual(swipe.resume(toward: -1, at: 14.1), .refused)
        }
    }

    func testDeliveryRunsOnceAndChecksBusyAndRowAction() throws {
        let plain = try option("pin")
        let fill = try option("archive", ["fill": .bool(true)])
        let update = try option("save", ["closeOnUpdate": .bool(true)])
        let row = element()
        let swipe = makeSwipe(row)
        withExtendedLifetime(row) {
            XCTAssertNil(swipe.deliver(plain, busy: true))
            XCTAssertFalse(swipe.delivered)
            XCTAssertEqual(swipe.deliver(plain), .close)
            XCTAssertTrue(swipe.delivered)
            XCTAssertTrue(swipe.delivering)
            XCTAssertNil(swipe.deliver(plain))
            swipe.finishDelivery()
            XCTAssertFalse(swipe.delivering)
            XCTAssertNil(swipe.deliver(plain))
            swipe.begin()
            swipe.refills = true
            XCTAssertEqual(swipe.deliver(fill), .fill)
            XCTAssertFalse(swipe.refills)
            swipe.finishDelivery()
            swipe.begin()
            XCTAssertEqual(swipe.deliver(update), .update)
            XCTAssertTrue(swipe.run.awaitsUpdate)
            swipe.finishDelivery()
            XCTAssertNil(swipe.deliver(plain))
        }
        let noActionRow = element(onReveal: nil)
        let noAction = makeSwipe(noActionRow, lists: lists(trailing: [fields("pin")]))
        withExtendedLifetime(noActionRow) {
            XCTAssertNotNil(noAction.element)
            XCTAssertNil(noAction.deliver(plain))
            XCTAssertFalse(noAction.delivered)
            XCTAssertFalse(noAction.delivering)
        }
    }

    func testCloseClearsTrackingCompletionAndPress() {
        let row = element()
        let swipe = makeSwipe(row)
        swipe.begin()
        swipe.pressed = 1
        swipe.completion = {}
        swipe.close(at: 12, animated: false)
        XCTAssertFalse(swipe.tracking)
        XCTAssertNil(swipe.pressed)
        XCTAssertNil(swipe.completion)
        XCTAssertEqual(swipe.time, 12)
    }

    func testTimeoutClosesOnlyAnActiveWaitingSession() throws {
        let update = try option("save", ["closeOnUpdate": .bool(true)])
        let row = element()
        let swipe = makeSwipe(row)
        withExtendedLifetime(row) {
            XCTAssertFalse(swipe.closeAfterUpdate(active: true))
            XCTAssertEqual(swipe.deliver(update), .update)
            swipe.finishDelivery()
            XCTAssertTrue(swipe.closeAfterUpdate(active: true))
            XCTAssertFalse(swipe.closeAfterUpdate(active: false))
            swipe.close(at: 12, animated: false)
            XCTAssertFalse(swipe.closeAfterUpdate(active: true))
        }
    }

    func testOptionsUpdatesFollowGroupsAndDestructionAndReplaceOnlyWithChanges() throws {
        let pin = fields("pin"), archive = fields("archive")
        let initial = lists(leading: [pin], trailing: [archive])
        let row = element()
        let swipe = makeSwipe(row, lists: initial, direction: 1)
        XCTAssertEqual(swipe.update(lists: initial, at: 11, rightToLeft: false, active: true, convert: { $0 }), .keep)
        let sameParsed = lists(leading: [pin], trailing: [.string("ignored")])
        XCTAssertNotEqual(initial, sameParsed)
        XCTAssertEqual(swipe.update(lists: sameParsed, at: 11, rightToLeft: false, active: true, convert: { $0 }), .keep)
        XCTAssertEqual(swipe.lists, sameParsed)
        let rename = lists(leading: [fields("pin", ["title": .string("Pin it")])], trailing: [archive])
        swipe.pressed = 1
        XCTAssertEqual(swipe.update(lists: rename, at: 11, rightToLeft: false, active: true, convert: { $0 }), .replace(close: false))
        XCTAssertEqual(swipe.options.first?.title, "Pin it")
        XCTAssertEqual(swipe.lists, rename)
        XCTAssertNil(swipe.pressed)
        let otherGroup = lists(leading: [fields("pin", ["animationGroup": .string("other")])], trailing: [archive])
        XCTAssertEqual(swipe.update(lists: otherGroup, at: 12, rightToLeft: false, active: true, convert: { $0 }), .ended)
        XCTAssertEqual(swipe.lists, rename)
        let destructive = lists(leading: [fields("pin", ["title": .string("Pin it"), "destructive": .bool(true)])], trailing: [archive])
        XCTAssertEqual(swipe.update(lists: destructive, at: 12, rightToLeft: false, active: true, convert: { $0 }), .ended)
        XCTAssertEqual(swipe.lists, rename)
        let regrouped = lists(leading: [fields("unpin", ["animationGroup": .string("pin")])], trailing: [archive])
        XCTAssertEqual(swipe.update(lists: regrouped, at: 13, rightToLeft: false, active: true, convert: { $0 }), .replace(close: false))
        XCTAssertEqual(swipe.options.map(\.id), ["unpin"])
        let equal = lists(leading: [fields("unpin", ["animationGroup": .string("pin")]), .string("ignored")], trailing: [archive])
        let waitingClosing = makeSwipe(row, lists: regrouped, direction: 1)
        waitingClosing.run.awaitUpdate()
        XCTAssertEqual(waitingClosing.update(lists: equal, at: 14, rightToLeft: false, active: false, convert: { $0 }), .keep)
        let waitingActive = makeSwipe(row, lists: regrouped, direction: 1)
        waitingActive.run.awaitUpdate()
        XCTAssertEqual(waitingActive.update(lists: equal, at: 14, rightToLeft: false, active: true, convert: { $0 }), .close)
        let changed = lists(leading: [fields("unpin", ["animationGroup": .string("pin"), "title": .string("Unpin")])], trailing: [archive])
        let replacingActive = makeSwipe(row, lists: regrouped, direction: 1)
        replacingActive.run.awaitUpdate()
        XCTAssertEqual(replacingActive.update(lists: changed, at: 14, rightToLeft: false, active: true, convert: { $0 }), .replace(close: true))
        let replacingClosing = makeSwipe(row, lists: regrouped, direction: 1)
        replacingClosing.run.awaitUpdate()
        XCTAssertEqual(replacingClosing.update(lists: changed, at: 14, rightToLeft: false, active: false, convert: { $0 }), .replace(close: false))
    }
}

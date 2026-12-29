import AppKit
import XCTest
@testable import LoomCompiler
import LoomCore
@testable import LoomUI

final class AccessibilityLabelTests: XCTestCase {
    func testHeadingDisambiguatesOnlyTheControlAfterIt() throws {
        _ = NSApplication.shared
        let source = """
        state hasHeading = true
        VStack {
            Text("FILES").hidden(!hasHeading)
            Button { Text("Open") }
            Button { Text("Open") }
            Text("Preview").hidden(!hasHeading)
            Button { Text("Close") }
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 160, height: 180)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        func buttonLabels() -> [String] {
            (view.accessibilityChildren() ?? []).compactMap { item in
                guard let element = item as? NSAccessibilityElement, element.accessibilityRole() == .button else { return nil }
                return element.accessibilityLabel()
            }
        }
        XCTAssertEqual(buttonLabels(), ["Files, Open", "Open", "Close"])
        view.runtime.set("hasHeading", .bool(false))
        view.updateNow()
        XCTAssertEqual(buttonLabels(), ["Open", "Open", "Close"])
    }

    func testSensitiveTextStaysOutOfTheRowAroundItWithoutVoiceOver() throws {
        try XCTSkipIf(NSWorkspace.shared.isVoiceOverEnabled)
        let source = "VStack { HStack { Text(\"Code\"); Text(\"1234\").accessibility(role: \"sensitive\") }.onTap { emit(\"copy\") } }"
        let view = try rendered(source, width: 160, height: 60, trust: .app)
        let row = try XCTUnwrap(view.runtime.root.layoutChildren.first)
        let info = view.accessibilityInfo(for: row, prefix: "")
        XCTAssertEqual(info.label, "Code")
        XCTAssertNil(info.value)
    }

    func testMarkdownLinksFollowTheCurrentTextOnAnExistingAccessibilityElement() throws {
        _ = NSApplication.shared
        let source = """
        state message = " [Guide](guide) "
        state opened = ""
        VStack {
            Text(message).markdown().onLink { opened = url }
            Text("[More](details)").markdown().onTap { opened = "row" }.onLink { opened = url }
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 100)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        let rows = try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(rows.count, 2)
        let tappable = try XCTUnwrap(rows.last)
        XCTAssertEqual(tappable.accessibilityRole(), .group)
        let link = try XCTUnwrap(tappable.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertTrue(link.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("details"))
        XCTAssertTrue(tappable.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("row"))

        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.accessibilityRole(), .link)
        XCTAssertEqual(row.accessibilityLabel(), "Guide")
        XCTAssertNil(row.accessibilityChildren())
        XCTAssertTrue(row.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("guide"))

        view.runtime.set("message", .string("📚 **Read** [A](first) or [東京](second)"))
        _ = view.runtime.flush()
        XCTAssertEqual(row.accessibilityRole(), .group)
        XCTAssertEqual(row.accessibilityLabel(), "📚 Read A or 東京")
        XCTAssertNil(row.accessibilityValue())
        let links = try XCTUnwrap(row.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(links.compactMap { $0.accessibilityLabel() }, ["A", "東京"])
        XCTAssertEqual(links.compactMap { $0.link?.range }, [NSRange(location: 8, length: 1), NSRange(location: 13, length: 2)])
        view.updateNow()
        XCTAssertTrue((view.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityChildren()?.first as? LoomAccessibilityElement === links.first)
        XCTAssertTrue(try XCTUnwrap(links.last).accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("second"))

        view.runtime.set("message", .string("**Done**"))
        view.updateNow()
        XCTAssertEqual(row.accessibilityRole(), .staticText)
        XCTAssertFalse(try XCTUnwrap(links.first).accessibilityPerformPress())
        XCTAssertEqual(row.accessibilityLabel(), "Done")
        XCTAssertEqual(row.accessibilityValue() as? String, "Done")
        XCTAssertNil(row.accessibilityChildren())
    }

    private func elements(_ source: String) throws -> (LoomView, [LoomAccessibilityElement]) {
        _ = NSApplication.shared
        let frame = CGRect(x: 0, y: 0, width: 320, height: 200)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(frame: frame)
        addTeardownBlock { window.close() }
        window.contentView = view
        view.updateNow()
        return (view, (view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement })
    }

    func testVoiceOverOffersTheSwipeActionsOfARow() throws {
        let pin = #".onTap { }.accessibilityAction("Pin") { log = log + ["own"] }"#
        for (row, names, expected) in [
            ("", ["Read", "Pin", "Archive"], ["read", "pin", "archive"]),
            (pin, ["Read", "Archive", "Pin"], ["read", "archive", "own"]),
        ] {
            let (view, items) = try elements("""
            state log = []
            state readID = "read"
            state readTitle = "Read"
            HStack { Text("Anna"); Spacer() }.fillWidth()\(row)
                .reveal(leading: [["id": readID, "title": readTitle]], trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive"]]) { log = log + [action] }
            """)
            let item = try XCTUnwrap(items.first)
            let element = try XCTUnwrap(item.element)
            let actions = item.accessibilityCustomActions() ?? []
            XCTAssertEqual(actions.map(\.name), names, row)
            for action in actions { XCTAssertEqual(action.handler?(), true, row) }
            XCTAssertEqual(view.runtime.value(of: "log"), .list(expected.map(Value.string)), row)

            view.runtime.set("readID", .string("readAll"))
            view.updateNow()
            let current = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
            XCTAssertTrue(current.element === element)
            let updated = current.accessibilityCustomActions() ?? []
            XCTAssertEqual(updated.map(\.name), names, row)
            XCTAssertEqual(actions.first?.handler?(), false, row)
            XCTAssertEqual(updated.first?.handler?(), true, row)
            XCTAssertEqual(view.runtime.value(of: "log"), .list((expected + ["readAll"]).map(Value.string)), row)
            view.runtime.set("readTitle", .string("Mark all as read"))
            view.updateNow()
            XCTAssertEqual(updated.first?.handler?(), false, row)
            XCTAssertEqual(view.runtime.value(of: "log"), .list((expected + ["readAll"]).map(Value.string)), row)
        }
    }

    func testANamedActionReplacesAHeldSwipeWithTheSameTitle() throws {
        let (view, items) = try elements("""
        state own = false
        state last = ""
        Rect().frame(width: 120, height: 50).onTap { }.accessibility("Chat")
            .accessibilityAction([own ? "Read" : ""]) { last = "named" }
            .reveal(leading: [["id": "read", "title": "Read"]]) { last = "swipe" }
        """)
        let held = try XCTUnwrap(items.first?.accessibilityCustomActions()?.first)
        view.runtime.set("own", .bool(true))
        view.updateNow()
        let current = try XCTUnwrap(items.first?.accessibilityCustomActions()?.first)
        XCTAssertEqual(current.name, held.name)
        XCTAssertEqual(held.handler?(), false)
        XCTAssertEqual(view.runtime.value(of: "last"), .string(""))
        XCTAssertEqual(current.handler?(), true)
        XCTAssertEqual(view.runtime.value(of: "last"), .string("named"))
    }

    func testAViewWithOnlyALabelIsReadUnlessItHoldsReadableViews() throws {
        let (_, items) = try elements("""
        VStack(spacing: 12) {
            ZStack(alignment: .leading) {
                Rect().fill(.track).fillWidth().frame(height: 8)
                Rect().fill(.accent).frame(width: "50%", height: 8)
            }.fillWidth().accessibilityLabel("Progress").accessibilityValue("Step 2 of 4")
            Rect().frame(width: 20, height: 20).onDrag { }.accessibilityLabel("Handle").accessibilityAction("Move up") { }
            VStack { Text("Anna") }.accessibilityLabel("Contact")
            VStack { TimePicker(time: ["hours": 9, "minutes": 30]) }.accessibilityLabel("Alarm")
            \(String(repeating: "VStack { ", count: 30))Text("Deep")\(String(repeating: " }.accessibilityLabel(\"Group\")", count: 30))
        }
        """)
        XCTAssertEqual(items.map { $0.accessibilityLabel() }, ["Progress", "Handle", "Anna", "Deep"])
        XCTAssertEqual(items.first?.accessibilityValue() as? String, "Step 2 of 4")
        XCTAssertEqual(items.dropFirst().first?.accessibilityCustomActions()?.map(\.name), ["Move up"])
    }

    func testAnExplicitValueOfATextAndAStepSliderIsRead() throws {
        let (_, items) = try elements("""
        state size = 1
        VStack {
            Text("5").accessibility("Unread", value: "5 messages")
            Text("Agree").accessibility(role: "checkBox", value: true)
            StepSlider(value: size, steps: ["S", "M"]).onChange { size = newValue }.accessibility("Size", value: "13 points")
            Text("Plain")
        }
        """)
        XCTAssertEqual(items.first?.accessibilityLabel(), "Unread")
        XCTAssertEqual(items.first?.accessibilityValue() as? String, "5 messages")
        XCTAssertEqual(items.dropFirst().first?.accessibilityValue() as? Int, 1)
        XCTAssertEqual(items.dropFirst(2).first?.accessibilityValue() as? String, "13 points")
        XCTAssertEqual(items.last?.accessibilityValue() as? String, "Plain")
    }

    func testASwitchWithATitleIsNamedByIt() throws {
        let (_, items) = try elements("""
        state on = true
        VStack { Toggle("Wi-Fi", isOn: $on); Toggle("Wi-Fi", isOn: $on).accessibilityLabel("Wireless") }
        """)
        XCTAssertEqual(items.map { $0.accessibilityLabel() }, ["Wi-Fi", "Wireless"])
    }

    func testVoiceOverReadsTheLabelOfSearchAndTokenFields() throws {
        _ = NSApplication.shared
        let source = """
        state query = ""
        state title = "Search members"
        VStack {
            SearchField("Search", text: $query).accessibilityLabel(title).id("search")
            TokenField("Add", text: $query, tokens: []).accessibilityLabel("Recipients").id("tokens")
            SearchField("Find", text: $query).id("plain")
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 160)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        func labels() -> [String?] {
            (view.accessibilityChildren() ?? []).map { ($0 as? NSAccessibilityProtocol)?.accessibilityLabel() }
        }
        XCTAssertEqual(labels(), ["Search members", "Recipients", "Find"])
        view.runtime.set("title", .string("Search chats"))
        view.updateNow()
        XCTAssertEqual(labels().first, "Search chats")
        let search = try XCTUnwrap(view.searchField(for: try XCTUnwrap(view.element(id: "search"))))
        search.change(state: .focus, animated: false)
        XCTAssertEqual(search.textInput.accessibilityLabel(), "Search chats")
    }

    func testVoiceOverPutsTheCursorIntoATextFieldInsteadOfSubmittingIt() throws {
        _ = NSApplication.shared
        let source = """
        state name = ""
        state sent = 0
        state locked = false
        VStack { TextField("Name", text: $name).onTap { sent += 1 }.disabled(locked).id("name") }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 100)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        let field = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(field.accessibilityRole(), .textField)
        field.setAccessibilityFocused(true)
        XCTAssertEqual(view.focusedFieldId, "name")
        view.focus(nil)
        window.makeFirstResponder(nil)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(field.accessibilityPerformPress())
        XCTAssertEqual(view.focusedFieldId, "name")
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        _ = field.accessibilityPerformPress()
        XCTAssertNil(view.focusedFieldId)
        XCTAssertEqual(view.runtime.value(of: "sent"), .int(0))
    }
}

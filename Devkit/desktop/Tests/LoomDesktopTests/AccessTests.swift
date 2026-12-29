@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class AccessTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }

    private func perform(_ screen: Screen, _ label: String, _ action: Access.Action, value: Double = .nan, text: String = "") throws {
        screen.perform(try node(screen, label), action, value: value, text: text)
        screen.frame(size, scale: 1, time: 0)
    }

    func testRowReadsItsTextsAndHidesDecoration() throws {
        let screen = try open("""
        state on = true
        VStack {
            HStack { Text("Wi-Fi"); Text("Home"); Text("›") }.onTap { emit("open") }
            HStack { Text("Sound"); Toggle(isOn: $on) }.onTap { on = !on }
            Text("hidden").accessibility(role: "none")
            Image("trash").onTap { emit("delete") }.accessibilityLabel("Delete")
        }
        """)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Wi-Fi", "Sound", "Delete"])
        XCTAssertEqual(nodes.map(\.role), [.button, .toggle, .button])
        XCTAssertEqual(nodes[0].value, "Home")
        XCTAssertEqual(nodes[1].on, true)
        try perform(screen, "Wi-Fi", .press)
        try perform(screen, "Sound", .press)
        XCTAssertEqual(events, ["open"])
        XCTAssertEqual(screen.accessNodes()[1].on, false)
    }

    func testAGivenValueIsReadInWordsOnly() throws {
        let nodes = try open("""
        state on = true
        VStack {
            Toggle("Wi-Fi", isOn: $on).accessibilityValue(false)
            Toggle("Wi-Fi", isOn: $on).accessibilityValue("Quiet")
            Image("box").checkmark("check").selected(true).accessibility("Agree", value: false)
            HStack { Text("Language"); Text("English") }.onTap { }.accessibilityValue("German ›")
            HStack { Text("Language"); Text("English") }.onTap { }.accessibilityValue(" ")
            Chart(type: .bars, series: [["id": "a", "name": "Joined", "values": [1, 2]]], title: "Members").accessibilityValue("rising")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Wi-Fi", "Wi-Fi", "Agree", "Language", "Language", "Members"])
        XCTAssertEqual(nodes.map(\.value), ["", "Quiet", "", "German", "", "rising"])
        XCTAssertEqual(nodes.map(\.on), [true, true, true, nil, nil, nil])
    }

    func testAPartOffersTheMenuAroundIt() throws {
        let screen = try open("""
        state off = false
        state name = ""
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                Text("Song").frame(height: 20)
                Button { Text("Play") }.frame(height: 20).onTap { emit("play") }.onMenu { emit("own") }.disabled(off)
                Segments(titles: ["A", "B"], selected: 0).frame(width: 100, height: 20)
                TextField("Name", text: $name).frame(height: 20)
            }.frame(width: 200, height: 100).onMenu { emit("row", x, y) }
            Text("Outside")
        }
        """)
        func offering() -> [String] { screen.accessNodes().filter { $0.allowed.contains(.menu) }.map(\.label) }
        XCTAssertEqual(offering(), ["Song", "Play", "A", "B"])
        for label in offering() { try perform(screen, label, .menu) }
        XCTAssertEqual(events, ["row 100 50", "own", "row 76.5 60", "row 123.5 60"])
        screen.runtime.set("off", .bool(true))
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(offering(), ["Song", "A", "B"])
        let row = try open("ScrollView { HStack { Text(\"Copy\").onTap { }.accessibility(\"Copy\", role: \"menuItem\") }.id(\"menu.0\") }")
        row.speak(row.element(withId: "menu.0"))
        XCTAssertEqual(row.accessNodes().filter(\.focused).map(\.label), ["Copy"])
    }

    func testAKeyEntryIsDescribedByItsGivenValue() throws {
        let nodes = try open("""
        state name = "Ann"
        VStack {
            KeyEntry(text: name, selection: [0, 0]).accessibility("Phone", value: "typed")
            KeyEntry(text: name, selection: [0, 0]).accessibility("Phone", value: "", help: "Type it")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map { [$0.label, $0.value, $0.help] }, [["Phone", "Ann", "typed"], ["Phone", "Ann", "Type it"]])
    }

    func testSecretInputsAreMarked() throws {
        let screen = try open("""
        state code = "12"
        VStack {
            CodeField(count: 4).secretField("secret").accessibilityLabel("Secret code")
            CodeField(count: 4, code: $code).accessibilityLabel("Open code")
            TextField("Password", text: $code).secure()
            TextField("Name", text: $code)
        }
        """)
        let marked = screen.accessNodes().map { ($0.element.style.accessibilityLabel + $0.element.style.placeholder, $0.flags & 1 << 15 != 0) }
        XCTAssertEqual(marked.filter { $0.0 == "Secret code" }.map(\.1), Array(repeating: true, count: 5))
        XCTAssertEqual(marked.filter { $0.0 == "Open code" }.map(\.1), Array(repeating: false, count: 5))
        XCTAssertEqual(marked.suffix(2).map(\.1), [true, false])
    }

    func testASwitchIsNamedByItsTitle() throws {
        let nodes = try open("""
        state on = true
        VStack {
            Toggle("Sounds", isOn: $on)
            Toggle("Sounds", isOn: $on).accessibilityLabel("Chat sounds")
            Text("Alerts").accessibility(role: "switch", value: "0")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Sounds", "Chat sounds", "Alerts"])
        XCTAssertEqual(nodes.map(\.role), [.toggle, .toggle, .toggle])
        XCTAssertEqual(nodes.map(\.on), [true, true, false])
    }

    func testPlainLabelsAndFormattedLinks() throws {
        let nodes = try open("""
        VStack {
            Text("  [Hello](url) 👋  ")
            Text("   ")
            Text("[Rules](https://example.com/rules)").markdown()
            Text(spans: [["text": "Help", "link": "https://example.com/help"]])
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["[Hello](url) 👋", "Rules", "Help"])
        XCTAssertEqual(nodes.map(\.role), [.text, .link, .link])
        XCTAssertEqual(nodes.map(\.link), [nil, "https://example.com/rules", "https://example.com/help"])
    }

    func testTextsAreReadWithoutTheSpaceAroundThem() throws {
        let nodes = try open("""
        VStack {
            Text("  Zürich\u{a0}")
            Text("\u{3000}Привет 👋 ")
            Text("[Terms](https://telegram.org/tos) ", markdown: true)
            HStack { Text(" Chat \u{2003}"); Text(" 12 › ") }.onTap { emit("open") }
            Text(" \u{2003} ")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Zürich", "Привет 👋", "Terms", "Chat"])
        XCTAssertEqual(nodes.map(\.role), [.text, .text, .link, .button])
        XCTAssertEqual(nodes.map(\.link), [nil, nil, "https://telegram.org/tos", nil])
        XCTAssertEqual(nodes[3].value, "12")
    }

    func testRowReadsOnlyTheSelectedPage() throws {
        let screen = try open("""
        state page = 0
        HStack {
            Text("Alerts")
            Pager(selection: $page) {
                for name, i in ["Home", "Work"] key name {
                    Group {
                        VStack {
                            Text(name).accessibilityHelp("Edit \\(name)")
                            Toggle(value: i == 1)
                        }
                    }.accessibility(role: "sensitive")
                }
            }
        }.onTap { emit("edit") }
        """)
        XCTAssertEqual(screen.accessNodes(readsSensitive: false).first?.value, "")
        let home = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first)
        XCTAssertEqual(home.value, "Home")
        XCTAssertEqual(home.help, "Edit Home")
        XCTAssertEqual(home.on, false)
        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        let work = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first)
        XCTAssertEqual(work.value, "Work")
        XCTAssertEqual(work.help, "Edit Work")
        XCTAssertEqual(work.on, true)
    }

    func testInactiveTextDoesNotHideThePagerLabel() throws {
        let screen = try open("""
        state page = 0
        Pager(selection: $page) {
            Image("photo")
            Text("Caption")
        }.accessibilityLabel("Photo")
        """)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Photo"])
        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Caption"])
    }

    func testPagerDoesNotOfferOrEditAnInactiveField() throws {
        let screen = try open("""
        state page = 0
        state name = "Ann"
        Pager(selection: $page) {
            VStack { TextField("First", text: $name) }
            VStack { TextField("Second") }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["First"])
        let first = try XCTUnwrap(screen.accessNodes().first { $0.label == "First" })
        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Second"])
        screen.perform(first, .focus, value: .nan, text: "")
        XCTAssertFalse(screen.editing)
        try perform(screen, "Second", .focus)
        screen.perform(first, .edit, value: .nan, text: "Bob")
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Second")
        screen.change(0) { $0.set("page", .int(0)) }
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.accessNodes().first?.value, "Ann")
    }

    func testControlsReportAndTakeValues() throws {
        let screen = try open("""
        state volume = 40
        state name = "Ann"
        state secret = "pass"
        VStack {
            Slider(value: $volume, min: 0, max: 100, step: 10).accessibilityLabel("Volume")
            TextField("Name", text: $name)
            TextField("Password", text: $secret).secure()
        }
        """)
        try perform(screen, "Volume", .increment)
        XCTAssertEqual(screen.accessNodes()[0].range?.value, 50)
        try perform(screen, "Volume", .edit, value: 500)
        XCTAssertEqual(screen.accessNodes()[0].range?.value, 100)
        try perform(screen, "Name", .edit, text: "Bob")
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes[1].value, "Bob")
        XCTAssertTrue(nodes[1].focused)
        XCTAssertEqual(nodes[2].role, .secret)
        XCTAssertEqual(nodes[2].value, "")
        XCTAssertFalse(nodes[2].allowed.contains(.edit))
    }

    func testSliderAdjustmentsAccumulateBeforeRedraw() throws {
        let screen = try open("""
        state volume = 0
        Slider(value: $volume, min: 0, max: 2, step: 1).accessibilityLabel("Volume")
            .onChange { emit("changed", volume) }
        """)
        let node = try XCTUnwrap(screen.accessNodes().first { $0.label == "Volume" })
        for _ in 0..<3 { screen.perform(node, .increment, value: .nan, text: "") }
        screen.perform(node, .decrement, value: .nan, text: "")
        XCTAssertEqual(events, ["changed 1", "changed 2", "changed 1"])
    }

    func testSliderCanReachAndLeaveAMaximumBetweenSteps() throws {
        let screen = try open("""
        state volume = 90
        Slider(value: $volume, min: 0, max: 100, step: 30).accessibilityLabel("Volume")
            .onChange { emit("changed", volume) }
        """)
        try perform(screen, "Volume", .increment)
        try perform(screen, "Volume", .increment)
        try perform(screen, "Volume", .decrement)
        try perform(screen, "Volume", .edit, value: 100)
        XCTAssertEqual(events, ["changed 100", "changed 70", "changed 100"])
    }

    func testASliderWithoutAStepMovesByATwentiethOfItsRange() throws {
        let screen = try open("""
        state volume = 40
        VStack {
            Slider(value: $volume, min: 0, max: 100).accessibilityLabel("Volume")
            Slider(0, min: -100, max: 100).accessibilityLabel("Balance").onChange { emit("balance", newValue) }
        }
        """)
        try perform(screen, "Volume", .increment)
        XCTAssertEqual(screen.accessNodes()[0].range?.value, 45)
        for _ in 0..<2 { try perform(screen, "Volume", .decrement) }
        XCTAssertEqual(screen.accessNodes()[0].range?.value, 35)
        try perform(screen, "Balance", .increment)
        try perform(screen, "Balance", .decrement)
        XCTAssertEqual(events, ["balance 10", "balance -10"])
    }

    func testAStepSliderThatCannotChangeOnlyReadsItsStep() throws {
        let screen = try open("StepSlider(value: 1, steps: [\"S\", \"M\", \"L\"]).accessibilityLabel(\"Size\")")
        let node = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertEqual(node.label, "Size")
        XCTAssertEqual(node.value, "M")
        XCTAssertEqual(node.allowed, .reveal)
    }

    func testDisabledTextLinkRejectsAccessibilityPresses() throws {
        let screen = try open("""
        state off = false
        VStack {
            Text("[Rules](https://example.com/rules)").markdown().disabled(off)
        }.onLink { emit("open", url) }
        """)
        let link = try XCTUnwrap(screen.accessNodes().first { $0.role == .link })
        XCTAssertTrue(link.allowed.contains(.press))
        screen.change(0) { $0.set("off", .bool(true)) }
        screen.frame(size, scale: 1, time: 1)
        let disabled = try XCTUnwrap(screen.accessNodes().first { $0.role == .link })
        XCTAssertFalse(disabled.enabled)
        XCTAssertFalse(disabled.allowed.contains(.press))
        screen.perform(link, .press, value: .nan, text: "")
        screen.perform(disabled, .press, value: .nan, text: "")
        XCTAssertEqual(events, [])

        screen.change(0) { $0.set("off", .bool(false)) }
        screen.frame(size, scale: 1, time: 2)
        screen.perform(disabled, .press, value: .nan, text: "")
        try perform(screen, "Rules", .press)
        XCTAssertEqual(events, ["open https://example.com/rules"])
    }

    func testDisabledAndRemovedViewsRefuseActions() throws {
        let screen = try open("""
        state shown = true
        VStack {
            Button { Text("Off") }.onTap { emit("off") }.disabled(true)
            if shown { Button { Text("Gone") }.onTap { emit("gone") } }
            Button { Text("Hide") }.onTap { shown = false }
        }
        """)
        let gone = try XCTUnwrap(screen.accessNodes().first { $0.label == "Gone" })
        try perform(screen, "Hide", .press)
        screen.perform(gone, .press, value: .nan, text: "")
        XCTAssertFalse(screen.accessNodes()[0].enabled)
        XCTAssertEqual(events, [])
    }

    func testNamedActionsAndAdjustableViews() throws {
        let screen = try open("""
        state size = 5
        VStack {
            Rect().frame(width: 30, height: 30).accessibility("Brush", value: "\\(size)")
                .accessibilityAdjustable(increment: { size = size + 1 }, decrement: { size = size - 1 })
            Text("Song").accessibilityAction(["Previous", "Next"]) { emit("step", action) }
        }
        """)
        try perform(screen, "Brush", .increment)
        XCTAssertEqual(screen.accessNodes()[0].value, "6")
        XCTAssertEqual(screen.accessNodes()[1].names, ["Previous", "Next"])
        try perform(screen, "Song", .named, value: 1)
        try perform(screen, "Song", .named, value: 9)
        XCTAssertEqual(events, ["step 1"])
    }

    func testMovableRowsOfferTheMovesThatStayInTheirRange() throws {
        let screen = try open("""
        state rows = ["Fixed", "One", "Two", "Three"]
        VStack(spacing: 0) {
            for row in rows key row { Text(row).moveDisabled(row == "Fixed") }.onMove { emit("move", from, to) }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.names), [[], ["Move Down"], ["Move Up", "Move Down"], ["Move Up"]])
        let two = try XCTUnwrap(screen.accessNodes().first { $0.label == "Two" })
        try perform(screen, "Two", .named, value: 1)
        try perform(screen, "Two", .named, value: 1)
        screen.perform(two, .named, value: 1, text: "")
        XCTAssertEqual(events, ["move 2 3"])
        try perform(screen, "Three", .named, value: 0)
        XCTAssertEqual(events, ["move 2 3", "move 2 1"])
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Fixed", "Three", "One", "Two"])
        XCTAssertEqual(screen.accessNodes().map(\.names), [[], ["Move Down"], ["Move Up", "Move Down"], ["Move Up"]])
    }

    func testADisabledRowOffersItsMovesToo() throws {
        let screen = try open("""
        state rows = ["One", "Two"]
        VStack(spacing: 0) {
            for row in rows key row { Text(row).disabled(row == "One") }.onMove { emit("move", from, to) }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.names), [["Move Down"], ["Move Up"]])
        try perform(screen, "One", .named, value: 0)
        XCTAssertEqual(events, ["move 0 1"])
    }

    func testAStripNamesItsMovesEarlierAndLaterBeforeItsOtherActions() throws {
        let screen = try open("""
        HStack(spacing: 0) {
            for chip in ["One", "Two"] key chip {
                Text(chip).frame(width: 100, height: 40).accessibilityAction("Open") { emit("open", chip) }
            }.onMove { emit("move", from, to) }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.names), [["Move Later", "Open"], ["Move Earlier", "Open"]])
        try perform(screen, "Two", .named, value: 1)
        try perform(screen, "Two", .named, value: 0)
        XCTAssertEqual(events, ["open Two", "move 1 0"])
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Two", "One"])
        screen.down(CGPoint(x: 100, y: 100), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.accessNodes().map(\.names), [["Open"], ["Open"]])
    }

    func testAMoveStopsAtAFixedRowThatIsNotBuiltYet() throws {
        let screen = try open("""
        state fixed = -1
        ScrollView {
            List(spacing: 0) {
                for row in range(100) key row { Text("\\(row)").frame(width: 300, height: 40).moveDisabled(row == fixed) }.onMove { emit("move", from, to) }
            }
        }
        """)
        let built = screen.accessNodes().count
        XCTAssertLessThan(built, 100)
        screen.change(0) { $0.set("fixed", .int(built)) }
        screen.frame(size, scale: 1, time: 1)
        try perform(screen, "\(built - 1)", .named, value: 1)
        XCTAssertEqual(events, [])
        try perform(screen, "\(built - 1)", .named, value: 0)
        XCTAssertEqual(events, ["move \(built - 1) \(built - 2)"])
    }

    private let folders = """
    state off = false
    VStack {
        Segments(titles: ["All", "Personal", "Work", "Channels", "Bots", "Unread"], selected: 0, fit: true).disabled(off).onChange { emit("tab", newValue) }.onTap { emit("tap") }
    }.frame(width: 200).accessibility("Folders", role: "tabGroup")
    """

    func testATabGroupReadsItsTabsAndPicksOneOutsideTheStrip() throws {
        prepareDesktopText()
        let screen = try open(folders), nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Folders", "All", "Personal", "Work", "Channels", "Bots", "Unread"])
        XCTAssertEqual(nodes.map(\.role), [.tabGroup] + Array(repeating: .radioButton, count: 6))
        XCTAssertEqual(nodes.first?.value, "")
        XCTAssertEqual(nodes.last?.frame.intersects(nodes[0].frame), false)
        try perform(screen, "Unread", .press)
        XCTAssertEqual(events, ["tab 5", "tap"])
        try perform(screen, "All", .press)
        XCTAssertEqual(events, ["tab 5", "tap", "tap"])
        screen.change(0) { $0.set("off", .bool(true)) }
        screen.frame(size, scale: 1, time: 0)
        try perform(screen, "Unread", .press)
        XCTAssertEqual(events, ["tab 5", "tap", "tap"])
    }

    func testRevealScrollsTheStripToTheTab() throws {
        prepareDesktopText()
        for rightToLeft in [false, true] {
            let screen = try open(folders, rightToLeft: rightToLeft), strip = try XCTUnwrap(screen.accessNodes().first).frame
            for label in ["Unread", "All"] {
                try perform(screen, label, .reveal)
                let tab = try XCTUnwrap(screen.accessNodes().first { $0.label == label }).frame
                XCTAssertTrue(strip.insetBy(dx: -0.5, dy: -0.5).contains(tab), label)
            }
        }
    }

    func testNamedSegmentsAreARadioGroupWithTheSelectedTitle() throws {
        let screen = try open("""
        state tab = 1
        Segments(titles: ["A", "B", "C"], binding: $tab).frame(width: 300, height: 40).accessibilityLabel("Tabs")
        """)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.role), [.radioGroup, .radioButton, .radioButton, .radioButton])
        XCTAssertEqual(nodes.map(\.label), ["Tabs", "A", "B", "C"])
        XCTAssertEqual(nodes.first?.value, "B")
        XCTAssertEqual(Set(nodes.map(\.part)).count, 4)
        try perform(screen, "Tabs", .press)
        XCTAssertEqual(screen.runtime.value(of: "tab"), .int(1))
        try perform(screen, "C", .press)
        XCTAssertEqual(screen.accessNodes().map(\.on), [nil, false, false, true])
        XCTAssertEqual(screen.accessNodes().first?.value, "C")
    }

    func testShowMenuOnASegmentOpensTheMenuForThatSegment() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            Segments(titles: ["All", "Missed", "Outgoing"], selected: 0).frame(width: 300, height: 100)
                .onMenu { emit("calls", segment, x, y, rootX, rootY) }
            Segments(titles: ["Day", "Auto", "Night"], selected: 0).frame(width: 300, height: 100).layoutDirection(.leftToRight)
                .onMenu { emit("theme", segment, x, y, rootX, rootY) }
        }
        """, rightToLeft: true)
        for node in screen.accessNodes() where node.allowed.contains(.menu) { screen.perform(node, .menu, value: .nan, text: "") }
        XCTAssertEqual(events, [
            "calls 0 248 50 248 50", "calls 1 150 50 150 50", "calls 2 52 50 52 50",
            "theme 0 52 50 52 150", "theme 1 150 50 150 150", "theme 2 248 50 248 150",
        ])
    }

    func testShowMenuOnAnotherViewReportsItsMiddleAndNoSegment() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            Rect().frame(width: 300, height: 120)
            Rect().frame(width: 300, height: 80).accessibility("Photo", role: "button").onMenu { emit("menu", segment, x, y, rootX, rootY) }
        }
        """)
        try perform(screen, "Photo", .menu)
        XCTAssertEqual(events, ["menu -1 150 40 150 160"])
    }

    func testDisabledAndRemovedSegmentsRefuseShowMenu() throws {
        let screen = try open("""
        state titles = ["All", "Missed"]
        state off = false
        Segments(titles: titles, selected: 0).disabled(off).onMenu { emit("menu", segment) }
        """)
        let nodes = screen.accessNodes()
        screen.change(0) { $0.set("titles", .list([.string("All")])) }
        screen.frame(size, scale: 1, time: 1)
        for node in nodes { screen.perform(node, .menu, value: .nan, text: "") }
        XCTAssertEqual(events, ["menu 0"])

        screen.change(0) { $0.set("off", .bool(true)) }
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.accessNodes().map(\.allowed), [.reveal])
        try perform(screen, "All", .menu)
        XCTAssertEqual(events, ["menu 0"])
    }

    func testRevealScrollsToTheView() throws {
        let screen = try open("""
        ScrollView { VStack { Rect().frame(width: 10, height: 500); Text("Row").frame(width: 80, height: 40); Rect().frame(width: 10, height: 500) } }
        """)
        try perform(screen, "Row", .reveal)
        let node = try XCTUnwrap(screen.accessNodes().first { $0.label == "Row" })
        XCTAssertTrue(CGRect(origin: .zero, size: size).contains(node.frame))
    }

    func testRevealKeepsTheViewInsideTheContentInsets() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \\(i)").frame(width: 80, height: i == 15 ? 120 : 40) } } }.contentInsets(top: 60, bottom: 50).fillWidth().fillHeight()
        """)
        func frame(_ label: String) throws -> CGRect { try XCTUnwrap(screen.accessNodes().first { $0.label == label }).frame }
        try perform(screen, "Row 10", .reveal)
        XCTAssertEqual(try frame("Row 10").maxY, 150)
        try perform(screen, "Row 9", .reveal)
        XCTAssertEqual(try frame("Row 10").maxY, 150)
        try perform(screen, "Row 3", .reveal)
        XCTAssertEqual(try frame("Row 3").minY, 60)
        try perform(screen, "Row 15", .reveal)
        XCTAssertEqual(try frame("Row 15").minY, 60)
        try perform(screen, "Row 0", .reveal)
        XCTAssertEqual(try frame("Row 0").minY, 60)
        try perform(screen, "Row 19", .reveal)
        XCTAssertEqual(try frame("Row 19").maxY, 150)
    }

    func testTabKeepsTheFieldInsideTheContentInsets() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { TextField("First").frame(height: 40); Rect().frame(width: 10, height: 300); TextField("Last").frame(height: 40); Rect().frame(width: 10, height: 300) } }.contentInsets(bottom: 50).fillWidth().fillHeight()
        """)
        for _ in 0..<2 {
            screen.key("tab", modifiers: 0)
            screen.frame(size, scale: 1, time: 0)
        }
        let field = try XCTUnwrap(screen.accessNodes().first { $0.focused })
        XCTAssertEqual(field.label, "Last")
        XCTAssertEqual(field.frame.maxY, 142)
    }

    func testRevealShowsALinkInsideTheContentInsets() throws {
        prepareDesktopText()
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { Text(spans: [["text": "Read the "], ["text": "rules", "link": "https://example.com/rules"]]).frame(width: 300, height: 200); Rect().frame(width: 10, height: 500) } }.contentInsets(top: 130).fillWidth().fillHeight()
        """)
        func link() throws -> CGRect { try XCTUnwrap(screen.accessNodes().first { $0.label == "rules" }).frame }
        XCTAssertEqual(try link(), .zero)
        try perform(screen, "rules", .reveal)
        XCTAssertEqual(try link().maxY, 200, accuracy: 0.01)
    }

    func testRevealMovesAScaledScrollViewByItsOwnPoints() throws {
        let screen = try open("""
        ZStack { ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \\(i)").frame(width: 80, height: 20) } } }.contentInsets(bottom: 50).frame(width: 100, height: 100).scale(2) }.fillWidth().fillHeight()
        """)
        try perform(screen, "Row 10", .reveal)
        XCTAssertEqual(try XCTUnwrap(screen.accessNodes().first { $0.label == "Row 10" }).frame.maxY, 100, accuracy: 0.01)
    }

    func testRevealUsesTheWholeViewWhenTheContentInsetsLeaveNoRoom() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \\(i)").frame(width: 80, height: 40) } } }.contentInsets(top: 220).fillWidth().fillHeight()
        """)
        try perform(screen, "Row 0", .reveal)
        XCTAssertEqual(try XCTUnwrap(screen.accessNodes().first { $0.label == "Row 0" }).frame.maxY, 200)
    }

    func testAnEmbeddedScreenIsReadInPlace() throws {
        let window = try open("VStack(spacing: 0) { Button(\"Back\").frame(width: 200, height: 40); Media(\"screen:child\").frame(width: 200, height: 60); TextField(\"Outer\").frame(width: 200, height: 40) }")
        let child = try open("state taps = 0\nVStack { Button(\"Send \\(taps)\").frame(width: 200, height: 30).onTap { taps += 1 }; TextField(\"Inner\").frame(width: 200, height: 30) }")
        let size = CGSize(width: 200, height: 140)
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        let nodes = window.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Back", "Send 0", "Inner", "Outer"])
        XCTAssertEqual(nodes[1].frame, CGRect(x: 0, y: 40, width: 200, height: 30))
        window.perform(nodes[3], .focus, value: 0, text: "")
        window.release(except: child)
        nodes[2].screen?.perform(nodes[2], .focus, value: 0, text: "")
        nodes[1].screen?.perform(nodes[1], .press, value: 0, text: "")
        window.frame(size, scale: 1, time: 0.1)
        let after = window.accessNodes()
        XCTAssertEqual(after.map(\.label), ["Back", "Send 1", "Inner", "Outer"])
        XCTAssertEqual(after.map(\.focused), [false, false, true, false])
    }

    func testASecretFieldKeepsItsText() throws {
        let screen = try open("VStack { TextField(\"Password\").secretField(\"password\").frame(width: 200, height: 40) }")
        screen.frame(CGSize(width: 200, height: 100), scale: 1, time: 0)
        screen.setText("password", "hunter")
        XCTAssertTrue(screen.focus(on: "password"))
        screen.frame(CGSize(width: 200, height: 100), scale: 1, time: 0.1)
        let node = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertEqual(node.role, .secret)
        XCTAssertEqual(node.value, "")
    }

    func testABusyControlIsReadAsLoading() throws {
        let screen = try open("""
        state waiting = true
        state on = true
        state level = 0.5
        state name = "Ann"
        VStack {
            VStack {
                Button("Send").onTap { }.busy(waiting)
                HStack { Text("Members") }.onTap { }.accessibility(label: "Members", value: "3")
                Toggle(isOn: $on).accessibilityLabel("Sound")
                Slider(value: $level).accessibilityLabel("Volume")
                Slider(value: $level).accessibility("Level", value: "half").busy(waiting)
                TextField("Name", text: $name).onTap { }
                Text("Plain")
            }.busy(waiting)
            Button("Stop").onTap { waiting = false }
        }
        """)
        func values() -> [String] { screen.accessNodes().map { "\($0.label): \($0.value)" } }
        XCTAssertEqual(values(), ["Send: Loading", "Members: 3, Loading", "Sound: ", "Volume: ", "Level: half, Loading", "Name: Ann", "Plain: ", "Stop: "])
        screen.environment.strings["VoiceOver.Common.Loading"] = "Lädt"
        XCTAssertEqual(values().prefix(2), ["Send: Lädt", "Members: 3, Lädt"])
        try perform(screen, "Stop", .press)
        XCTAssertEqual(values(), ["Send: ", "Members: 3", "Sound: ", "Volume: ", "Level: half", "Name: Ann", "Plain: ", "Stop: "])
    }

    func testBusyControlsReportOnlyAvailableActions() throws {
        let screen = try open("""
        state waiting = true
        state tab = 0
        VStack {
            VStack {
                Button("Send").onTap { emit("sent") }.accessibilityAction("Later") { emit("later") }
                Segments(titles: ["Day", "Night"], binding: $tab)
            }.busy(waiting)
            Button("Stop").onTap { waiting = false }
        }
        """)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Send", "Day", "Night", "Stop"])
        for node in nodes.prefix(3) {
            XCTAssertFalse(node.enabled, node.label)
            XCTAssertTrue(node.allowed.isEmpty, node.label)
            XCTAssertTrue(node.names.isEmpty, node.label)
        }
        try perform(screen, "Send", .press)
        XCTAssertTrue(events.isEmpty)
        try perform(screen, "Stop", .press)
        let ready = screen.accessNodes()
        XCTAssertEqual(ready.first?.names, ["Later"])
        XCTAssertTrue(ready.prefix(3).allSatisfy { $0.enabled && $0.allowed.contains(.press) })
        try perform(screen, "Send", .press)
        XCTAssertEqual(events, ["sent"])
    }

    func testABusyViewBlocksTheScreenEmbeddedInIt() throws {
        let window = try open("state waiting = true\nVStack { VStack { Media(\"screen:child\").frame(width: 200, height: 100) }.busy(waiting); Button(\"Stop\").onTap { waiting = false } }")
        let child = try open("VStack { Button(\"Send\").frame(width: 200, height: 40).onTap { emit(\"send\") }.accessibilityAction(\"Later\") { emit(\"later\") } }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        let waiting = try XCTUnwrap(window.accessNodes().first { $0.label == "Send" })
        XCTAssertFalse(waiting.enabled)
        XCTAssertEqual(waiting.allowed, [])
        XCTAssertEqual(waiting.names, [])
        try perform(window, "Stop", .press)
        let ready = try XCTUnwrap(window.accessNodes().first { $0.label == "Send" })
        XCTAssertTrue(ready.enabled)
        XCTAssertTrue(ready.allowed.contains(.press))
        XCTAssertEqual(ready.names, ["Later"])
    }

    func testStaticTextReadsItsValueAfterItsLabel() throws {
        let nodes = try open("""
        VStack {
            HStack { Text("Total"); Text("$5") }.accessibility(role: "staticText")
            Text("$7").accessibility("Balance", role: "staticTextValue")
            Text("$9").accessibility(role: "staticTextValue")
            Text("Plain")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Total, $5", "Balance, $7", "$9", "Plain"])
        XCTAssertEqual(nodes.map(\.role), [.text, .text, .text, .text])
    }

    func testControlsWithTheSameNameAreReadWithTheTextBeforeThem() throws {
        let screen = try open("""
        VStack {
            Text("SOUND")
            Text("Edit").onTap { emit("sound") }
            Text("Photos")
            Text("Edit").onTap { emit("photos") }
            Text("Finish")
            Text("Done").onTap { emit("done") }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["SOUND", "Sound, Edit", "Photos", "Photos, Edit", "Finish", "Done"])
    }

    func testATappableImageStaysReachableInAContainerWithALabel() throws {
        let nodes = try open("""
        VStack {
            HStack { VStack { Image("trash").frame(width: 20, height: 20).onTap { emit("delete") } } }.accessibilityLabel("Toolbar")
            HStack { Image("trash").frame(width: 20, height: 20) }.accessibilityLabel("Logo")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.role), [.button, .group])
        XCTAssertEqual(nodes.last?.label, "Logo")
        XCTAssertTrue(nodes[0].allowed.contains(.press))
    }

    func testAnAdjustableViewOfAnyKindIsASlider() throws {
        let screen = try open("""
        VStack {
            Progress(0.5).accessibilityLabel("Level").accessibilityAdjustable(increment: { emit("up") }, decrement: { emit("down") })
            Progress(0.5).accessibilityLabel("Loading")
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.role), [.slider, .progress])
    }

    func testAdjustableTextIsASliderAndAViewWithOnlyALabelIsRead() throws {
        let nodes = try open("""
        VStack {
            Text("Speed").accessibility("Speed", value: "50%").accessibilityAdjustable(increment: { emit("up") }, decrement: { emit("down") })
            Rect().frame(width: 40, height: 8).accessibilityLabel("Progress").accessibilityValue("Step 2 of 4")
            VStack { Text("Anna") }.accessibilityLabel("Contact")
            VStack { TimePicker(time: ["hours": 9, "minutes": 30]) }.accessibilityLabel("Alarm")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.prefix(3).map(\.role), [.slider, .group, .text])
        XCTAssertEqual(nodes.prefix(3).map(\.label), ["Speed", "Progress", "Anna"])
        XCTAssertEqual(nodes.prefix(2).map(\.value), ["50%", "Step 2 of 4"])
        XCTAssertTrue(nodes[0].allowed.contains(.adjust))
        XCTAssertGreaterThan(nodes.count, 3)
        XCTAssertFalse(nodes.contains { $0.label == "Alarm" || $0.label == "Contact" })
    }

    func testSensitiveTextStaysOutOfTheRowAroundIt() throws {
        let screen = try open("""
        VStack {
            HStack { Text("Code"); Text("1234").accessibility(role: "sensitive") }.onTap { emit("copy") }
            HStack { Text("Phone"); VStack { Text("5678") }.accessibility(role: "sensitive") }.onTap { emit("call") }
        }
        """)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Code", "Phone"])
        XCTAssertEqual(screen.accessNodes().map(\.value), ["", ""])
    }

    func testAPartlyStyledLinkIsOneLink() throws {
        prepareDesktopText()
        let screen = try open("""
        VStack {
            Text("[Read the **full** rules](https://example.com/rules)").markdown()
            Text("See [the **full** rules](https://example.com/rules) or [help](https://example.com/help)").markdown()
            Text("[One](https://example.com/one)[Two](https://example.com/two)").markdown()
        }.onLink { emit("open", url) }
        """)
        let links = screen.accessNodes().filter { $0.role == .link }
        XCTAssertEqual(links.map(\.label), ["Read the full rules", "the full rules", "help", "One", "Two"])
        for link in links { screen.perform(link, .press, value: .nan, text: "") }
        XCTAssertEqual(events, ["rules", "rules", "help", "one", "two"].map { "open https://example.com/" + $0 })
    }

    func testATextWithAStateRoleReportsItsState() throws {
        let nodes = try open("""
        VStack {
            Text("Day").accessibility(role: "radioButton", value: true)
            Text("Night").accessibility(role: "radio", value: 0)
            Text("Sound").onTap { }.accessibility("Mute", role: "checkBox", value: 1)
            Text("Speed").accessibility(value: "Fast")
        }
        """).accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Day", "Night", "Mute", "Speed, Fast"])
        XCTAssertEqual(nodes.map(\.role), [.radioButton, .radioButton, .checkBox, .text])
        XCTAssertEqual(nodes.map(\.on), [true, false, true, nil])
        XCTAssertEqual(nodes.map(\.value), ["", "", "", ""])
    }

    func testAnActionThatTookThePlaceOfAnotherDoesNotRunForIt() throws {
        let screen = try open("""
        state names = ["Read", "Delete"]
        Text("Message").accessibilityAction(names) { emit("message", names[action]); names = ["Delete"] }
        """)
        let node = try XCTUnwrap(screen.accessNodes().first)
        for _ in 0..<2 { screen.perform(node, .named, value: 0, text: "") }
        XCTAssertEqual(events, ["message Read"])
        try perform(screen, "Message", .named, value: 0)
        XCTAssertEqual(events, ["message Read", "message Delete"])
    }

    func testAnActionWithoutANameIsNotOffered() throws {
        let screen = try open("""
        VStack {
            Text("Message").accessibilityAction(["Reply", "", "Delete"]) { emit("message", action) }
            Text("Date").accessibilityAction("") { emit("date") }
        }
        """)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.names), [["Reply", "Delete"], []])
        for index in 0..<3 { screen.perform(nodes[0], .named, value: Double(index), text: "") }
        XCTAssertEqual(events, ["message 0", "message 2"])
    }
}

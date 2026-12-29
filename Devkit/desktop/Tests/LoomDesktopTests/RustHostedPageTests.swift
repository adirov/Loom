#if os(Linux) || os(Windows)
import CLoomHost
import LoomUI
import LoomWireBytes
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

struct HostedFrames {
    struct Frame: Decodable {
        let picture: Data, offsets: [Double]?, values: [Data?]?, selection: [String?]?, count: Int?, events: [String]?, film: [Data]?
        func decodedValues() throws -> [Value?] {
            try XCTUnwrap(values).map { data in
                guard let data else { return nil }
                var reader = LoomRustReader(Array(data))
                return try XCTUnwrap(reader.value())
            }
        }
        func singleValue() throws -> Value? { try XCTUnwrap(decodedValues().first) }
    }
    private static let swiftFrames = Result { () throws -> [String: [Frame]] in
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("CheckScreens/RustHostedPage.json.zst")
        let bytes = try XCTUnwrap(LoomZstandard.frames(Array(Data(contentsOf: url))[...], expected: 32963862))
        return try JSONDecoder().decode([String: [Frame]].self, from: Data(bytes))
    }
    private var frameIndex = 0
    mutating func next(_ name: String) throws -> Frame { try next(name, in: Self.swiftFrames.get()) }
    mutating func next<T>(_ name: String, in frames: [String: [T]]) throws -> T {
        defer { frameIndex += 1 }
        return try XCTUnwrap((frames["\(LoomSystem.current).\(name)"] ?? frames[name])?.dropFirst(frameIndex).first)
    }
}

final class RustHostedPageTests: XCTestCase {
    private let size = CGSize(width: 400, height: 240), listSize = CGSize(width: 300, height: 400)
    private var reference = HostedFrames(), selection: [String?]?

    override func setUp() {
        super.setUp()
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        hold(Screen.rustKeys, true) { Screen.rustKeys = $0 }
        hold(Screen.copy, Screen.copy) { Screen.copy = $0 }
    }

    private func open(_ source: String, _ size: CGSize, _ parts: [String: Screen] = [:], libraries: LoomLibraries = .standard) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source, libraries: libraries), title: "", size: size, state: [:], libraries: libraries)
        screen.embedded = { parts[$0] }
        return screen
    }

    private func compare(_ message: String = "", _ picture: (Bool) throws -> (Data, pages: [Screen], count: Int)) throws {
        var expected = 0
        let shown = try [true, false].map { rust -> Data in
            if !rust && RustHostedPage.rustOnly {
                let frame = try reference.next(name)
                XCTAssertEqual(frame.count, expected, message)
                selection = frame.selection
                return frame.picture
            }
            RustHostedPage.isOn = rust
            let (data, pages, count) = try picture(rust)
            expected = count
            for page in pages {
                XCTAssertEqual(page.drawsRustPage, rust, message)
                XCTAssertEqual(page.runtime.value(of: "count"), .int(count), message)
            }
            return data
        }
        XCTAssertEqual(shown[0], shown[1], message)
    }

    func testUnconfirmedGroupKeepsThePublicSibling() throws {
        let row = #"HStack { ZStack { Rect().fill(.red).frame(width: 40, height: 20) }PLACE; Rect().fill(.green).frame(width: 30, height: 20) }"#
        func shot(_ modifier: String) throws -> Data { try pictureData(open(row.replacingOccurrences(of: "PLACE", with: modifier), size)) }
        XCTAssertEqual(try shot(".preventsCapture()"), try shot(".opacity(0)"))
        XCTAssertNotEqual(try shot(".preventsCapture()"), try shot(""))
    }

    private func counter(_ width: Int) -> String {
        """
        state count = 0
        VStack {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: \(width), height: 60).onTap { count += 1 }
            if count == 0 { Text("Leaves").transition("fade/3/linear|fade/3/linear") }
        }
        """
    }

    func testRustArtworkKeepsItsHandleWhenTheSourceChanges() throws {
        let images = try Images(icons: nil, media: nil), clock = Clock()
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: images)
        let page = RustHostedPage(clock, RowSwipes(type: type, images: images, clock: clock))
        let first = loom_image_create(), second = loom_image_create()
        defer { [first, second].forEach { loom_image_close($0) } }
        XCTAssertTrue(loom_image_show(first, 1, 2, [255, 0, 0, 255, 0, 0, 255, 255], 8))
        XCTAssertTrue(loom_image_show(second, 2, 1, [0, 255, 0, 255, 255, 255, 0, 255], 8))

        let firstStable = try XCTUnwrap(page.stableArtworks(["film": first])?["film"])
        let secondStable = try XCTUnwrap(page.stableArtworks(["film": second])?["film"])
        XCTAssertEqual(firstStable, secondStable)
        XCTAssertNotEqual(firstStable, second)
        XCTAssertEqual(loom_image_width(firstStable), 2)
        XCTAssertEqual(loom_image_height(firstStable), 1)
        var pixels = [UInt8](repeating: 0, count: 8)
        XCTAssertTrue(loom_image_copy(firstStable, &pixels, pixels.count))
        XCTAssertEqual(pixels, [0, 255, 0, 255, 0, 255, 255, 255], "blue comes first in a copy")

        for index in 0..<120 {
            XCTAssertEqual(loom_image_width(firstStable), 2, "\(index)")
            let source = loom_image_create()
            XCTAssertTrue(loom_image_show(source, 1, 1, [UInt8(index), 0, 0, 255], 4))
            _ = page.stableArtworks(["frame\(index)": source])
            page.retireArtworkSlots()
            loom_image_close(source)
        }
        XCTAssertEqual(loom_image_width(firstStable), 0, "read before a new picture takes the free number")
    }

    func testTheRustPageDrawsAsSwiftAfterPressesThatChangeItsState() throws {
        let source = """
        state count = 0
        VStack(spacing: 16) {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: 400, height: 100).onTap { count += 1 }
        }
        """
        try compare { _ in
            let screen = try open(source, size)
            return (try pictureData(screen, steps: [.click(200, 150), .wait(1), .click(200, 150), .wait(1)]), [screen], 2)
        }
    }

    func testAThemeThatChangesReachesTheOpenRustPageOnce() throws {
        let source = "VStack { Text(\"Words\").font(\"body\").foreground(\"accent\") }.fillWidth().fillHeight().background(\"card\")"
        let night = try Palette(file: nil, name: "Night"), serif = FontSpec(LoomFontFamily.serif.font(13, weight: .regular))
        let changes: [(String, (inout Palette) -> Void)] = [
            ("one color", { $0.adopt(["accent": Ink(1, 0, 0)], fonts: $0.fonts) }),
            ("one size", { $0.adopt([:], fonts: $0.fonts.merging(["body": (24, "regular")]) { $1 }) }),
            ("family", { $0.write(in: "serif", nativeFonts: [:]) { _, _, _ in serif } }),
            ("font of the app", { $0.write(in: "", nativeFonts: ["body": FontSpec(.systemFont(ofSize: 24))]) { _, _, _ in nil } }),
            ("another palette", { $0 = night }),
        ]
        func shot(_ screen: Screen) throws -> (picture: Data, page: UInt64) {
            let picture = try pictureData(screen, steps: [.wait(1)])
            return (picture, try XCTUnwrap(screen.hostedPage?.handle))
        }
        for (name, change) in changes {
            for inPlace in [false, true] where !inPlace || ["one color", "another palette"].contains(name) {
                let screen = try open(source, size), message = "\(name), \(inPlace ? "in place" : "by wear")"
                screen.theme.adopt([:], fonts: screen.theme.fonts)
                screen.wear(screen.theme)
                let before = try shot(screen)
                var next = screen.theme
                change(&next)
                if inPlace { change(&screen.theme) } else { screen.wear(next) }
                let after = try shot(screen), later = try shot(screen)
                let fresh = try open(source, size)
                fresh.wear(next)
                XCTAssertNotEqual(after.picture, before.picture, message)
                XCTAssertEqual(after.picture, try shot(fresh).picture, message)
                XCTAssertEqual(later.picture, after.picture, message)
                XCTAssertEqual(later.page, after.page, message)
            }
        }
    }

    func testAFieldWithPaddingIsAsTallAsInSwift() throws {
        for options in [".padding(leading: 30)", ".padding(h: 16)", ".padding(leading: 4, trailing: 30)"] {
            let fields = [120, 128, 140, 200].map { "TextField(\"Note\", text: $note).lineLimit(4)\(options).background(\"#C0D8F0\").frame(width: \($0))" }
            let source = "state count = 0\nstate note = \"hello wonderful world of things\"\nHStack { \(fields.joined(separator: "; ")) }"
            try compare(options) { _ in
                let screen = try open(source, CGSize(width: 640, height: 100))
                return (try pictureData(screen), [screen], 0)
            }
        }
    }

    func testOnlyAnEmptySecretHostDrawsThePublicPlaceholderInRust() throws {
        let field = "TextField(\"Password\").secretField(\"word\").frame(width: 200, height: 30)"
        let later = "state on = false\nVStack { Button(\"On\").frame(width: 400, height: 100).onTap { on = true }; if on { \(field) } }"
        for source in [field, later, "component Door() { \(field) }\nVStack { Door() }", "ScrollView { VStack { for i in range(9) key i { \(field) } } }", "Text(\"\").secretText(\"word\")"] {
            try compare(source) { rust in
                let screen = try open(source, size), empty = try pictureData(screen)
                XCTAssertEqual(screen.drawsRustPage, rust, source)
                let pressed = try pictureData(screen, steps: [.click(200, 50), .wait(1)])
                XCTAssertEqual([screen.editing, screen.drawsRustPage], [source == field, rust && source != field], source)
                screen.setSecretText("held", for: "word")
                let protected = try pictureData(screen, steps: [.wait(1)])
                XCTAssertFalse(screen.drawsRustPage, source)
                return (empty + pressed + protected, [], 0)
            }
        }
    }

    func testARustPageInAPartOfAnotherPageDrawsAsSwiftAndTakesPresses() throws {
        try compare { _ in
            let part = try open(counter(200), CGSize(width: 240, height: 160))
            let whole = try open("VStack { Text(\"Above\"); Media(\"screen:child\").frame(width: 240, height: 160) }", size, ["screen:child": part])
            return (try pictureData(whole, steps: [.click(200, 160), .wait(1)]), [part], 1)
        }
    }

    func testARustPageThatIsTurnedScaledFadedBlendedOrRoundedDrawsAsSwiftAndTakesPresses() throws {
        let looks = [(".rotation(90)", 180, 190), (".scale(1.4)", 280, 145), (".scale(x: 1.3, y: 0.7)", 285, 135), (".opacity(0.6)", 200, 140), (".blend(\"multiply\")", 200, 140), (".cornerRadius(topLeading: 40, bottomTrailing: 20).scale(1.2).opacity(0.7)", 200, 140),
                     (".offset(x: 13.3, y: 7.7).scale(0.83).rotation(20).opacity(0.7).blend(\"multiply\")", 200, 140), (".cornerRadius(20).frame(width: 210, height: 126).background(.white).cornerRadius(60).clip().offset(x: on ? 0 : 30).animation(duration: 4, curve: \"linear\").onAppear { on = true }", 200, 140), (".opacity(on ? 1 : 0.2).scale(on ? 1 : 0.6).animation(duration: 4, curve: \"linear\").onAppear { on = true }", 200, 135)]
        for (look, x, y) in looks {
            try compare(look) { _ in
                let part = try open(counter(180), CGSize(width: 200, height: 120))
                let whole = try open("state on = false\nZStack { Rect().fill(\"#80C0A0\").frame(width: 120, height: 240); Media(\"screen:child\").frame(width: 200, height: 120)\(look) }", size, ["screen:child": part])
                return (try pictureData(whole, steps: [.click(Double(x), Double(y)), .wait(1)]), [part], 1)
            }
        }
    }

    private func compareMarked(_ content: String, _ acts: [(Screen) -> Void], marks: [Bool], active: Bool = true, line: UInt = #line) throws {
        for (scale, count) in [1.0, 2].flatMap({ scale in (1...acts.count).map { (scale, $0) } }) {
            var words: [[String?]] = []
            try compare("\(content), \(scale)x, step \(count)") { _ in
                let screen = try open("state count = 0\nVStack(alignment: .leading, spacing: 0) { \(content); Spacer() }.padding(12).frame(width: 400, height: 240)", size)
                screen.painter.glass.keyWindow = { active }
                var marked: [String?] = []
                let picture = try film(screen, size, scale, steps: count + 1) { index in
                    if index > 0 {
                        acts[index - 1](screen)
                        marked.append(screen.selectedText)
                    }
                }
                words.append(marked)
                return (picture, [screen], 0)
            }
            XCTAssertEqual(words[0], RustHostedPage.rustOnly ? try XCTUnwrap(selection) : words[1], content, line: line)
            XCTAssertEqual(words[0].map { $0 != nil }, Array(marks.prefix(count)), content, line: line)
        }
    }
    private func press(_ x: Double, _ y: Double, clicks: Int = 1, shift: Bool = false, to end: CGPoint? = nil) -> (Screen) -> Void {
        { screen in
            let p = CGPoint(x: x, y: y), modifiers: UInt32 = shift ? 1 : 0
            screen.down(p, button: 0, clicks: clicks, modifiers: modifiers)
            if let end { screen.move(end, held: true, modifiers: modifiers) }
            screen.up(end ?? p, button: 0, clicks: clicks, modifiers: modifiers)
        }
    }

    func testReplacingAnEmojiKeepsTheSessionUntilFocusChanges() throws {
        prepareDesktopText()
        let screen = try open("state draft = \"a😀b\"\nVStack { for i in range(2) key i { TextField(text: $draft).id(\"same\").frame(width: 150, height: 36) } }", size)
        _ = try film(screen, size, 1, steps: 1) { _ in screen.key("tab", modifiers: 0) }
        let session = try XCTUnwrap(screen.editorSession), first = try XCTUnwrap(screen.rustFieldElement)
        screen.edit(1, session: session, range: 1..<3, text: "中", selected: 1..<1)
        screen.frame(CGSize(width: 440, height: 240), scale: 1, time: 1)
        XCTAssertEqual(screen.editorSession, session)
        let page = try XCTUnwrap(screen.hostedPage?.handle), caret = try XCTUnwrap(Screen.rustCaret(session, 1..<1))
        screen.runtime.environment = DefaultEnvironment(strings: ["Language.Name": "Arabic"])
        screen.session.engine.rightToLeft = true
        screen.repaint(dark: true)
        screen.frame(CGSize(width: 440, height: 240), scale: 2, time: 2)
        XCTAssertEqual(screen.session.engine.measurePage(screen.runtime, size).width, 150)
        XCTAssertEqual(screen.hostedPage?.handle, page)
        XCTAssertEqual(screen.fieldFrame(session)?.size, CGSize(width: 150, height: 36))
        XCTAssertTrue(Screen.composesInRust)
        XCTAssertEqual(screen.editorSession, session)
        XCTAssertEqual(try XCTUnwrap(Screen.rustCaret(session, 1..<1)).midY, caret.midY, accuracy: 1)
        screen.edit(0, session: session, range: nil, text: "文", selected: nil)
        screen.key("tab", modifiers: 0)
        let second = try XCTUnwrap(screen.editorSession)
        XCTAssertNotEqual(second, session)
        XCTAssertNil(screen.fieldFrame(session))
        XCTAssertFalse(try XCTUnwrap(screen.rustFieldElement) === first)
        screen.key("tab", modifiers: 1)
        XCTAssertNotEqual(try XCTUnwrap(screen.editorSession), second)
        screen.edit(0, session: session, range: nil, text: "late", selected: nil)
        XCTAssertEqual(screen.runtime.value(of: "draft"), .string("a文b")); XCTAssertTrue(screen.drawsRustPage)
    }

    func testMarkedTextOnARustPageLooksAsInSwift() throws {
        let text = "Text(\"Words that can be marked\").font(size: 15).selectable()"
        for active in [true, false] {
            try compareMarked(text, [press(40, 20, clicks: 2), press(150, 20, shift: true), press(40, 20, clicks: 3), press(300, 200)], marks: [true, true, true, false], active: active)
        }
    }

    func testMarkedTextOverLinesOnARustPageLooksAsInSwift() throws {
        for (look, text) in [
            (".textAlign(.leading)", "One line and then another one that is longer than its box"),
            (".textAlign(.trailing)", "Some first line\\n\\nand after an empty line"),
            (".textAlign(.center).lineHeight(24)", "מילים שאפשר לסמן כאן and some Latin words"),
            (".lineLimit(2)", "Words that go on for much longer than the two lines they are given here"),
            (".markdown()", "A [link](a), **bold** and `code` over more than one line of the text"),
        ] {
            try compareMarked("Text(\"\(text)\").font(size: 15).frame(width: 180)\(look).selectable()", [press(110, 20, to: CGPoint(x: 125, y: 40)), press(110, 20, to: CGPoint(x: 90, y: 56))], marks: [true, true])
        }
    }

    func testMarkedTextInAListMovesWithTheListOnARustPage() throws {
        let list = "ScrollView { LazyVStack(spacing: 6) { for i in range(30) key i { Text(\"Row \\(i) with words\").font(size: 15).textAlign(.leading).frame(width: 260, height: 24).selectable() } } }.frame(width: 300, height: 200)"
        try compareMarked(list, [press(45, 54, clicks: 2), { _ = $0.scroll(CGPoint(x: 150, y: 100), dx: 0, dy: -20, precise: true) }, press(45, 100, clicks: 3)], marks: [true, true, true])
    }

    func testSpokenRowsRejectEarlierRevisions() throws {
        let screen = try open("state rows = [1,2]\nstate count = 0\nVStack(spacing: 0) { for row in rows key row { Text(\"Same\").frame(width: 100, height: 40).accessibilityAction([\"Choose\", \"Flip\"]) { if action == 1 { rows = [2,1] } else { count += row } } }; Text(\"hidden value\").accessibility(role: \"sensitive\"); Spacer() }", CGSize(width: 100, height: 120))
        func read() throws -> [Access.Node] {
            _ = try pictureData(screen, steps: [.wait(1)]); XCTAssertTrue(screen.drawsRustPage)
            let nodes = screen.accessNodes(readsSensitive: false, in: CGRect(x: 0, y: 0, width: 100, height: 54))
            XCTAssertFalse(nodes.contains { $0.label.contains("hidden value") || $0.value.contains("hidden value") })
            return nodes.filter { $0.label == "Same" }
        }
        let old = try read(), held = try XCTUnwrap(old.last)
        XCTAssertEqual(old.map(\.frame.height), [40, 14])
        screen.perform(try XCTUnwrap(old.first), .named, value: 1, text: "")
        screen.perform(held, .named, value: 0, text: "")
        XCTAssertEqual(screen.runtime.value(of: "count"), .int(0))
        screen.runtime.set("rows", .list([.int(2), .int(1)]))
        let moved = try XCTUnwrap(read().first); XCTAssertEqual(moved.id, held.id)
        screen.perform(held, .named, value: 0, text: "")
        screen.runtime.set("rows", .list([.int(1)]))
        let fresh = try XCTUnwrap(read().first)
        for (node, expected) in [(moved, 0), (fresh, 1)] {
            screen.perform(node, .named, value: 0, text: ""); XCTAssertEqual(screen.runtime.value(of: "count"), .int(expected))
        }
    }

    func testAScreenReaderHearsAndUsesARustPageAsASwiftPage() throws {
        let source = """
        state count = 0
        state log = ""
        state on = false
        state rows = ["One", "Two"]
        state level = 2.0
        VStack(spacing: 4) {
            HStack { Text("Night") Toggle(isOn: $on).padding(5).rotation(30) }.rotation(30)
            Text(log).onTap { log = log + "t" }.accessibility("Log", value: log)
            for row in rows key row { Text(row).accessibilityAction("Open") { log = log + row } }.onMove { rows = ["Two", "One"] }
            Slider(value: $level, min: 0, max: 10).frame(width: 120, height: 20).accessibility("Level")
        }
        """
        let steps: [(String, Access.Action, Double)] = [("Log", .press, 0), ("Night", .press, 0), ("", .press, 0), ("Two", .named, 1), ("One", .named, 0), ("Level", .increment, 0), ("Level", .edit, 7)]
        try compare { rust in
            let screen = try open(source, size)
            var heard: [String] = []
            for (label, action, value) in [("", .focus, 0)] + steps {
                screen.accessNodes().first { $0.label == label }.map { screen.perform($0, action, value: value, text: "") }
                _ = try pictureData(screen, steps: [.wait(1)])
                XCTAssertEqual(screen.accessNodes().allSatisfy { $0.owner is RustHostedPage }, rust)
                heard += screen.accessNodes().map { "\($0.role) \($0.label) \($0.value) \($0.flags) \($0.names) \($0.frame.applying(.init(scaleX: 100, y: 100)).integral)" }
            }
            return (Data(heard.joined(separator: "\n").utf8), [screen], 0)
        }
    }

    func testTwoRustPagesInOnePageEachKeepTheirPlaceUnderSwiftGlass() throws {
        let source = """
        ZStack {
            HStack(spacing: 0) {
                Media("screen:a").frame(width: 200, height: 160)
                Media("screen:b").frame(width: 200, height: 160)
            }
            VStack { Text("Glass").frame(width: 160, height: 30).glass(); Spacer() }.padding(44)
        }
        """
        try compare { _ in
            let parts = try ["screen:a", "screen:b"].map { ($0, try open(counter(180), CGSize(width: 200, height: 160))) }
            let whole = try open(source, size, Dictionary(uniqueKeysWithValues: parts))
            return (try pictureData(whole, steps: [.click(100, 130), .wait(1), .click(300, 130), .wait(1)]), parts.map(\.1), 1)
        }
    }

    func testAChangeWithATimeMovesOnTheRustPageAsInSwift() throws {
        var room = 0
        let libraries = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("room", [], access: .app, summary: "")])]).merged(with: .standard)
        libraries.implement("app.room") { _ in .int(room) }
        let source = """
        import app
        state count = 0
        state on = false
        state far = 0
        on timed() { withAnimation(0.4) { on = !on } }
        on plain() { on = !on }
        on slide() { withAnimation(0.4) { far = far == 0 ? 60 : 0 } }
        on two() { withAnimation(0.2) { on = !on }; withAnimation(0.6) { far = 60 } }
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 60, height: 40).offset(x: on ? 200 : 20, y: 20).opacity(on ? 1 : 0.3)
            Rect().fill("#0000ff").frame(width: 60, height: 40).offset(x: 20 + far + app.room(), y: 90)
            if on { Rect().fill("#00ff00").frame(width: 60, height: 40).offset(x: 20, y: 160).transition("|fade") }
        }.frame(width: 400, height: 240)
        """
        for steps in [[1: "timed"], [1: "plain"], [1: "spring"], [1: "two"], [1: "slide", 4: "slide"], [1: "plain", 4: "timed"], [1: "refresh"], [1: "timed refresh"]] {
            for last in 0 ..< 13 {
                try compare("\(steps) \(last)") { _ in
                    room = 0
                    let screen = try open(source, size, libraries: libraries)
                    var frame = 0
                    return (try captureData(size, frame: { scale in
                        let runtime = screen.runtime, step = steps[frame] ?? ""
                        if step == "spring" { runtime.animateNextFlush(0.5, curve: .spring(response: 0.5, bounce: 0.3)) }
                        _ = runtime.handle(step == "spring" ? "plain" : step == "timed refresh" ? "timed" : step)
                        if step.hasSuffix("refresh") { room = 60; runtime.animateNextFlush(0.4); runtime.refreshEnvironment() }
                        screen.frame(self.size, scale: scale, time: 1 + Double(frame) * 0.06)
                    }, step: { _ in frame += 1; return frame <= last }), [screen], 0)
                }
            }
        }
    }

    private typealias Act = (Screen) -> Void
    private func joined(_ parts: [Act]...) -> [Act] { parts.flatMap { $0 } }
    private let lift: Act = { _ = $0.lift() }
    private let rest: Act = { _ in }
    private func rests(_ count: Int) -> [Act] { Array(repeating: rest, count: count) }
    private func wheel(_ dy: Double, _ precise: Bool = true, at y: Double = 260, dx: Double = 0) -> Act { { _ = $0.scroll(CGPoint(x: 150, y: y), dx: dx, dy: dy, precise: precise) } }
    private func glide(_ dy: Double) -> Act { { _ = $0.glide(CGPoint(x: 150, y: 260), dx: 0, dy: dy) } }
    private func press(_ y: Double) -> Act { { $0.down(CGPoint(x: 150, y: y), button: 0, clicks: 1, modifiers: 0) } }
    private func release(_ y: Double) -> Act { { $0.up(CGPoint(x: 150, y: y), button: 0, clicks: 1, modifiers: 0) } }
    private func tap(_ y: Double) -> [Act] { [press(y), release(y)] }

    private func beside(_ picture: Data) throws -> [UInt8] {
        let shown = try XCTUnwrap(TestPNG.decode(picture))
        return (0 ..< shown.rgba.count).lazy.filter { $0 / 4 % shown.width < 290 }.map { shown.rgba[$0] }
    }

    private func compareScrolling(_ acts: [Act], stacks: [String] = ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"], pictures: [Int], held least: Int, special: String = "", foot: String = "", width: String = "280", height: String = "24 + (i % 5) * 7", jumps: Bool = false, movesBar: Bool = false, alone: Bool = false, rolls: Bool = false, look: String = "", line: UInt = #line) throws {
        for rows in stacks {
            let row = ##"Text("Row \(i) \(last == i ? "on" : "")").padding(6).frame(width: "## + width + ", height: " + height + ##").background(last == i ? "#ff8800" : "#dde4ff").onTap { last = i; log = log + "\(i)," }"## + look
            let source = """
            import scroll
            state rows = []
            state last = -1
            state draft = "a"
            state log = ""
            state box = null
            state wide = false
            on timed() { withAnimation(0.3) { wide = !wide } }
            \(alone ? "" : #"VStack(spacing: 0) { Text("Last \(log)").frame(width: 300, height: 40)"#)
                ScrollView\(foot.isEmpty ? "" : "(anchor: .bottom)") { \(rows) { for i in rows key i { \(special)\(row)\(special.isEmpty ? "" : " }") } } }.frame(width: 300\(foot.isEmpty ? ", height: \(alone ? 400 : 360)" : ""))
                \(foot)
            \(alone ? "" : "}")
            """
            try compareRun(source, acts, names: ["log"], state: ["rows": .list((100..<300).map(Value.int))], rows: rows, pictures: pictures, held: least, jumps: jumps, movesBar: movesBar, rolls: rolls, line: line)
        }
    }

    private typealias Played = (picture: Data, offsets: [Double], values: [Value?])

    private func playLists(_ source: String, _ acts: [Act], _ names: [String], _ state: [String: Value], steps: Int, held least: Int?, rolls: Bool = false, libraries: LoomLibraries = .standard, line: UInt, start: (Screen) throws -> Void = { _ in }) throws -> (rust: Played, swift: Played) {
        func play(rust: Bool) throws -> Played {
            if !rust && RustHostedPage.rustOnly {
                let frame = try reference.next(name), offsets = try XCTUnwrap(frame.offsets), values = try frame.decodedValues()
                XCTAssertEqual(offsets.count, steps, line: line)
                XCTAssertEqual(values.count, names.count, line: line)
                return (frame.picture, offsets, values)
            }
            RustHostedPage.isOn = rust
            let screen = try Screen(document: LoomCompiler.compile(source, libraries: libraries), title: "", size: listSize, state: state, libraries: libraries)
            try start(screen)
            var offsets: [Double] = [], held = 0
            let picture = try film(screen, listSize, 1, steps: steps) { step in
                offsets.append(Double(screen.hostedPage?.scrollOffset?.y ?? screen.runtime.root.firstScrollDescendant?.scrollOffset.y ?? -1))
                held += screen.drawsRustPage ? 1 : 0
                acts[step](screen)
                if rust, step == 1, names.contains("sum") { XCTAssertTrue(screen.glideOwner?.kind == .page, line: line) }
                if rolls { screen.rollWheel() }
            }
            if rust { XCTAssertGreaterThanOrEqual(held, steps == acts.count ? least ?? (steps / 3 + 1) : least == nil ? 2 : 1, line: line) } else { XCTAssertEqual(held, 0, line: line) }
            return (picture, offsets, names.map { screen.runtime.value(of: $0) })
        }
        return try (play(rust: true), play(rust: false))
    }

    private func compareRun(_ source: String, _ acts: [Act], names: [String], state: [String: Value] = [:], rows: String = "", pictures: [Int] = [3, 4, 5, 9, 12, 20, 30, 47, 50, 51, 52, 53, 54, 56, 60, 70], held least: Int? = nil, jumps: Bool = false, movesBar: Bool = false, rolls: Bool = false, libraries: LoomLibraries = .standard, line: UInt = #line, start: (Screen) throws -> Void = { _ in }) throws {
        hold(Screen.rollsWheel, rolls) { Screen.rollsWheel = $0 }
        for steps in pictures.filter({ $0 <= acts.count }) + [acts.count] {
            let (rust, swift) = try playLists(source, acts, names, state, steps: steps, held: least, rolls: rolls, libraries: libraries, line: line, start: start)
            XCTAssertEqual(rust.values, swift.values, "\(rows) \(steps)", line: line)
            if !jumps, !names.contains("page"), !movesBar || !rows.hasPrefix("Lazy") { for (step, pair) in zip(rust.offsets, swift.offsets).enumerated() { XCTAssertEqual(pair.0, pair.1, accuracy: 0.01, "\(rows) \(steps) step \(step)", line: line) } }
            if names.contains("y"), let y = swift.values[0]?.asDouble, y > 0, rust.picture != swift.picture {
                let a = try XCTUnwrap(TestPNG.decode(rust.picture)), b = try XCTUnwrap(TestPNG.decode(swift.picture))
                XCTAssertEqual(a.rgba.count, b.rgba.count)
                XCTAssertTrue(a.rgba.dropFirst(80 * 300 * 4).elementsEqual(b.rgba.dropFirst(80 * 300 * 4)))
                XCTAssertLessThanOrEqual(zip(a.rgba, b.rgba).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1, "\(steps)", line: line)
            } else if !jumps { XCTAssertTrue(try rust.picture == swift.picture || movesBar && beside(rust.picture) == beside(swift.picture), "\(rows) \(steps)", line: line) }
        }
    }

    func testRowPartsAreScopedToTheListDuringPlacement() throws {
        let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../Tests/Fixtures/row-owners.loom")
        let view = LoomView(document: try LoomCompiler.compile(String(contentsOf: source, encoding: .utf8)), frame: CGRect(x: 0, y: 0, width: 200, height: 90), trust: .app)
        view.set("rows", .list((0..<60).map(Value.int)))
        view.updateNow()
        XCTAssertTrue(view.showsRustRows)
        XCTAssertEqual(view.rowPart(key: .int(1), id: "part", within: "right")?.frame.minX, 138)
        XCTAssertNil(view.rowPart(key: .int(1), id: "part"))
    }

    func testRowsStayBelowTheBarOfAWindowAndItsModalAsInSwift() throws {
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(LoomView.makeSurface, { try? Screen($0) }) { LoomView.makeSurface = $0 }
        let document = try LoomCompiler.compile(##"""
        state last = -1
        state rows = []
        ScrollView {
            VStack(spacing: 0) {
                for i in rows key i {
                    Text("Row \(i)").frame(width: 280, height: 40)
                        .background(last == i ? "#ff8800" : "#dde4ff").hoverColor("#00ff00").onTap { last = i }
                }
            }
        }.frame(width: 300, height: 400)
        """##)
        func run(_ rust: Bool, _ steps: Int) throws -> (picture: Data, last: Value?, offset: CGFloat?) {
            if !rust && RustHostedPage.rustOnly {
                let frame = try reference.next(name)
                return (frame.picture, try frame.singleValue(), frame.offsets?.first.map { CGFloat($0) })
            }
            RustHostedPage.isOn = rust
            let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: self.listSize), trust: .app)
            let screen = try XCTUnwrap(view.screen)
            screen.runtime.set("rows", .list((0 ..< 20).map(Value.int)))
            view.updateNow()
            func bar(_ height: CGFloat) { _ = screen.fitList(in: self.listSize, inset: height, scale: 1, time: 0) }
            bar(50)
            let acts: [Act] = [
                { $0.move(CGPoint(x: 150, y: 70), held: false) }, press(70), release(70),
                { _ = $0.lift() }, wheel(-120), { _ in bar(64) },
                { _ in view.setScrollInsets(top: 46, bottom: 60) }, wheel(-1000), rest,
                { _ in view.setScrollInsets(top: 0, bottom: 0) }, wheel(1000), rest
            ]
            let picture = try film(screen, self.listSize, 1, steps: steps) { step in
                XCTAssertEqual(screen.drawsRustPage, rust, "\(step)")
                acts[step](screen)
            }
            XCTAssertEqual(screen.drawsRustPage, rust, "\(steps)")
            let offset = screen.hostedPage?.scrollOffset?.y ?? view.firstScroll()?.scrollOffset.y
            if steps == 0 { XCTAssertEqual(screen.accessNodes().first { $0.label == "Row 0" }?.frame.minY, 50) }
            if steps >= 3 { XCTAssertEqual(screen.runtime.value(of: "last"), .int(0)) }
            if steps == 5 { XCTAssertEqual(offset, 120) }
            if steps == 9 || steps == 12 {
                screen.wakeHostedPage()
                XCTAssertEqual(view.firstScroll()?.furthestScrollOffset, steps == 9 ? 506 : 400)
            }
            return (picture, screen.runtime.value(of: "last"), offset)
        }
        for steps in [0, 1, 3, 5, 6, 7, 9, 12] {
            let rust = try run(true, steps), swift = try run(false, steps)
            XCTAssertEqual(rust.last, swift.last, "\(steps)")
            XCTAssertEqual(rust.offset, swift.offset, "\(steps)")
            XCTAssertTrue(rust.picture == swift.picture, "\(steps)")
        }
    }

    func testRowsStayBelowTheBarWhenTabAndScrollToChooseARow() throws {
        prepareDesktopText()
        let source = #"""
        import scroll
        ScrollView {
            VStack(spacing: 0) {
                for i in range(24) key i {
                    Button("Row \(i)").id("row\(i)").frame(width: 280, height: 40).onTap { scroll.to("row12", "top", false) }
                }
            }
        }.frame(width: 300, height: 400)
        """#
        func run(_ rust: Bool, _ acts: [Act]) throws -> Data {
            if !rust && RustHostedPage.rustOnly { return try reference.next(name).picture }
            RustHostedPage.isOn = rust
            let screen = try open(source, self.listSize)
            _ = screen.measure(width: self.listSize.width, limit: self.listSize.height, inset: 46, scale: 1, time: 0)
            let picture = try film(screen, self.listSize, 1, steps: acts.count) { i in
                if i == 0 {
                    XCTAssertEqual(screen.drawsRustPage, rust)
                    XCTAssertEqual(screen.accessNodes().first { $0.label == "Row 0" }?.frame.minY, 46)
                }
                acts[i](screen)
            }
            XCTAssertEqual(screen.drawsRustPage, rust)
            if acts.count == 1 { XCTAssertEqual(screen.focused?.style.id, "row0") }
            if acts.count == 4 {
                screen.wakeHostedPage()
                let row = try XCTUnwrap(find(screen, "row12"))
                XCTAssertEqual(screen.window(row).apply(.zero).y, 46)
            }
            return picture
        }
        let tab: Act = { $0.key("tab", modifiers: 0) }
        for acts in [[tab], [wheel(60), rest], [press(65), release(65), rest, rest]] {
            XCTAssertTrue(try run(true, acts) == run(false, acts), "\(acts.count)")
        }
        func noList(_ rust: Bool) throws -> Data {
            if !rust && RustHostedPage.rustOnly { return try reference.next(name).picture }
            RustHostedPage.isOn = rust
            let screen = try open("Text(\"No rows\")", self.listSize)
            XCTAssertNil(screen.fitList(in: self.listSize, inset: 50, scale: 1, time: 0).list)
            let picture = try paintedData(self.listSize) { screen.frame(self.listSize, scale: $0, time: 0) }
            XCTAssertEqual(screen.drawsRustPage, rust)
            return picture
        }
        XCTAssertEqual(try noList(true), try noList(false))
    }

    func testAPageWithAListScrollsInRustAsInSwiftAndTakesPressesOnTheRightRow() throws {
        let acts = joined([wheel(-13), wheel(-400), wheel(-2000), wheel(-37.5), press(260), release(260), wheel(-90), wheel(150), press(300), release(300), press(120), release(120)], rests(120), [wheel(-700), { $0.key("home", modifiers: 0) }], rests(120), [wheel(-333), press(200), release(200), wheel(-3, false)], rests(120), [press(330), release(330), rest])
        try compareScrolling(acts, pictures: [4, 5, 6, 7, 11, 133], held: 200)
        try compareScrolling([wheel(-21), wheel(-44), rest], stacks: ["LazyVStack"], pictures: [1], held: 3, foot: "Text(\"Footer\").frame(height: 30).geometry($box)", look: ".busy(wide)")
    }

    func testKeysMoveAListThatRustScrolledAndGivesBackAsInSwift() throws {
        let ends = Array(repeating: wheel(-900), count: 12)
        let runs: [[Act]] = [
            joined([wheel(-333), key("pagedown")], rests(120), [wheel(-41), press(200), release(200)], rests(120), [key("down"), rest, wheel(-7), key("pageup")], rests(120), [wheel(12), press(260), release(260), rest]),
            joined([wheel(-500), key("pagedown"), rest, rest, wheel(-30), wheel(-30)], rests(120), [key("end")], rests(120), [wheel(55), key("home")], rests(120), [wheel(-20), press(200), release(200), rest]),
            joined([wheel(-60), wheel(-70), lift, glide(-65), glide(-50), key("pagedown"), rest, rest], rests(120), [wheel(-20), key("up", 32), key("up", 32), rest, press(200), release(200), rest]),
            joined([wheel(9), wheel(20), key("pagedown")], rests(120), [wheel(-15), press(200), release(200), rest]),
            joined(ends, [wheel(-40), key("pageup")], rests(120), [wheel(25), press(200), release(200), rest]),
        ]
        for acts in runs { try compareScrolling(acts, pictures: [2, 3, 5, 8, 14, 16, 40, 130].filter { $0 < acts.count }, held: 20, movesBar: true) }
    }

    func testPressesBesideAndOnTheKnobMoveAListOnceInRustAsInSwift() throws {
        func bar(_ y: Double, _ shift: UInt32 = 0) -> Act { { $0.down(CGPoint(x: 296, y: y), button: 0, clicks: 1, modifiers: shift) } }
        func drag(_ y: Double) -> Act { { $0.move(CGPoint(x: 296, y: y), held: true) } }
        func lift(_ y: Double) -> Act { { $0.up(CGPoint(x: 296, y: y), button: 0, clicks: 1, modifiers: 0) } }
        let acts = [rest, bar(390), lift(390), rest, bar(390), drag(380), rest, lift(380), bar(200, 4), drag(260), rest, lift(260), bar(60), lift(60), rest, bar(230), drag(120), lift(120), wheel(-40), bar(390), lift(390), rest]
        try compareScrolling(acts, stacks: ["VStack(spacing: 3)"], pictures: [2, 5, 7, 9, 11, 14, 17, 20], held: 3)
        try compareScrolling([rest, bar(390), lift(390), rest, bar(390), lift(390), rest, bar(45), lift(45), rest], stacks: ["LazyVStack(spacing: 3)"], pictures: [2, 5, 8], held: 3, movesBar: true)
    }

    func testAChangeWithATimeRunsWhileAListScrollsGlidesOrIsPulledInRustAsInSwift() throws {
        let timed: Act = { _ = $0.runtime.handle("timed") }
        let runs: [[Act]] = [
            joined([wheel(-300), timed, rest, wheel(-40), rest, wheel(-30), press(200), release(200)], rests(24), [wheel(-20), press(200), release(200), rest]),
            joined([wheel(-60), wheel(-70), lift, glide(-65), timed, glide(-50), glide(-40), glide(-30), glide(-20)], rests(24), [wheel(-20), press(200), release(200), rest]),
            joined([wheel(9), wheel(20), timed, wheel(5), rest, lift], rests(24), [wheel(-20), press(200), release(200), rest]),
            joined([wheel(9), wheel(20), lift, timed, rest, timed], rests(24), [wheel(-20), press(200), release(200), rest]),
        ]
        for (width, height) in [("wide ? 200 : 280", "24 + (i % 5) * 7"), ("280", "(wide ? 34 : 24) + (i % 5) * 7")] {
            for acts in runs { try compareScrolling(acts, pictures: Array(3...11), held: 20, width: width, height: height) }
        }
    }

    func testAViewThatFollowsAListOfAnotherPageMovesWithItWhileRustScrolls() throws {
        func over(_ x: Double, _ y: Double) -> Act { { $0.parent?.move(CGPoint(x: x, y: y), held: false) } }
        func click(_ x: Double, _ y: Double) -> Act { { over(x, y)($0); $0.parent?.click(CGPoint(x: x, y: y)) } }
        let acts: [Act] = [rest, wheel(-30), wheel(-25), rest, wheel(-40), lift, glide(-30), glide(-20), glide(-10), rest, wheel(50), rest,
                           over(56, 92), wheel(-20), rest, wheel(40), rest, click(56, 92), click(100, 30), wheel(-90), click(88, 37), over(5, 195), wheel(-1000), wheel(1175), rest, click(10, 160)]
        var pictures: Set<Data> = []
        for steps in 1 ... acts.count {
            try compare("\(steps)") { rust in
                let list = try open("ScrollView { VStack(spacing: 2) { for i in range(90) key i { Rect().fill(i % 2 == 0 ? \"#dde4ff\" : \"#ffeedd\").frame(width: 300, height: 20) } } }.fillWidth().fillHeight()", self.listSize)
                let over = try open("state count = 0\nZStack(alignment: .topLeading) { Rect().fill(count % 2 == 0 ? \"#ff0000\" : \"#00aa00\").hoverColor(\"#0000ff\").frame(width: 20, height: 20).offset(y: 150).scrollPath(offset: 0, at: [0, 200], x: [0, 90], y: [150, 10]).onTap { count += 1 } }.fillWidth().fillHeight()", self.listSize)
                over.paintsBackground = false
                over.scrollPathPage = { [weak list] in list }
                for screen in [list, over] { screen.clock.uptime = { 0 } }
                let page = try open("ZStack(alignment: .topLeading) { Media(\"list\").fillWidth().fillHeight(); Media(\"over\").frame(width: 300, height: 400) }.fillWidth().fillHeight()", self.listSize, ["list": list, "over": over])
                let picture = try film(page, self.listSize, 1, steps: steps) { acts[$0](list) }
                XCTAssertEqual(list.drawsRustPage, rust, "\(steps)")
                pictures.insert(picture)
                return (picture, [over], [18, 21, 26].filter { $0 <= steps }.count)
            }
        }
        XCTAssertGreaterThan(pictures.count, 15)
    }

    func testStripsAndListsInAListScrollInRustAsInSwift() throws {
        let special = """
        if i % 7 == 3 {
            ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 4) { for j in range(14) key j { Text("\\(i) \\(j)").frame(width: 60, height: 50).background(last == j ? "#ff8800" : "#cce8cc").onTap { last = j; log = log + "s\\(j)," } } } }.frame(width: 280, height: 50)
        } else if i == 109 {
            ScrollView { VStack(spacing: 2) { for j in range(9) key j { Text("in \\(j)").frame(width: 260, height: 30).background(last == j ? "#ff8800" : "#eeccee").onTap { last = j; log = log + "n\\(j)," } } } }.frame(width: 280, height: 90)
        } else {
        """
        let acts = joined([wheel(0, at: 90, dx: -130), wheel(0, at: 90, dx: -40), lift, press(90), release(90), wheel(-120, at: 90), lift, wheel(-60, at: 340), lift, press(340), release(340), wheel(-300, at: 340), lift, rest, wheel(-700, at: 260), lift, wheel(0, at: 200, dx: -90), press(200), release(200), rest, { $0.runtime.set("last", .int(2)) }, rest, wheel(900, at: 200), lift, press(340), release(340)], rests(20))
        try compareScrolling(acts, pictures: Array(1...26), held: 1, special: special)
    }

    func testAPressOnAStripPulledSidewaysLeavesItWhereItIs() throws {
        let special = """
        if i == 104 {
            ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 4) { for j in range(14) key j { Text("\\(j)").frame(width: 60, height: 50).background(last == j ? "#ff8800" : "#cce8cc").onTap { last = j; log = log + "s\\(j)," } } } }.frame(width: 280, height: 50)
        } else {
        """
        for (first, back) in [(20.0, 30.0), (-5000, -30)] {
            let acts = joined([wheel(0, at: 230, dx: first), wheel(0, at: 230, dx: back)], tap(230), [wheel(0, at: 230, dx: back / 3), lift], Array(repeating: rest, count: 30), tap(230), [rest])
            try compareScrolling(acts, pictures: [2, 3, 4, 5, 6, 38], held: acts.count, special: special)
        }
    }

    func testAJumpToARowIsDrawnBySwiftAndTheListGoesOnInRust() throws {
        let special = #"""
        if i % 50 == 3 {
            Text("Jump").frame(width: 280, height: 30).id("row\(i)").onTap { scroll.to("row\((i + 50) % 200 + 100)", "top", i > 200) }
        } else {
        """#
        let acts = joined([wheel(-30), press(125), release(125), rest, rest, wheel(-5), press(50), release(50), rest, rest], rests(160), [wheel(-60), press(260), release(260), rest])
        try compareScrolling(acts, stacks: ["VStack(spacing: 3)"], pictures: [2, 3, 4, 5, 6, 8, 12], held: 60, special: special)
    }

    func testAPressWhileAListIsPulledLeavesItWhereItIs() throws {
        let top = joined([wheel(9), wheel(20)], tap(200), [lift, rest], tap(200), rests(6), [wheel(-300)], tap(200), [wheel(-20), rest])
        let end = joined(Array(repeating: wheel(-350), count: 22), [wheel(-137), wheel(-20)], tap(200), [lift, rest], tap(200), rests(6), [wheel(300)], tap(200), [wheel(20), rest])
        for (acts, start) in [(top, 0), (end, 21)] { try compareScrolling(acts, pictures: [4, 6, 8, 10, 16].map { $0 + start }, held: acts.count) }
    }

    func testAPressAfterAJumpMeetsTheRowUnderItInRustAsInSwift() throws {
        for height in ["24 + (i % 5) * 7", "20 + (i * 37 % 11) * 26"] {
            let middle = joined([wheel(-4000)], tap(200), [wheel(-35)], tap(200), [rest, wheel(1500)], tap(200), [wheel(-70), rest])
            try compareScrolling(middle, pictures: [], held: middle.count, height: height, jumps: true)
            let end = joined([wheel(-90000), rest], tap(200), [wheel(300)], tap(200), [wheel(-90)], tap(200), [rest])
            try compareScrolling(end, pictures: [], held: end.count, height: height, jumps: true)
        }
    }

    func testAVerticalSliderUsesTheRustWheelWhileRustDrawsThePage() throws {
        let screen = try open("state level = 0.5\nSlider(value: $level, vertical: true).onChange { emit(\"volume\", newValue) }", CGSize(width: 40, height: 100))
        var changes: [Value] = []
        screen.hear { _, args in changes += args }
        XCTAssertTrue(screen.usesRustWheel)
        _ = try paintedData(screen.size) { screen.frame(screen.size, scale: $0, time: 1) }
        XCTAssertTrue(screen.drawsRustPage)
        for (dy, precise, level) in [(6.0, true, 0.6), (-560, false, 0.6 - 14.0 / 60), (60, true, 1), (60, true, 1)] {
            XCTAssertTrue(screen.scroll(CGPoint(x: 20, y: 50), dx: 0, dy: dy, precise: precise))
            XCTAssertEqual(screen.runtime.value(of: "level"), .double(level))
        }
        XCTAssertEqual(changes, [.double(0.6), .double(0.6 - 14.0 / 60), .double(1)])
    }

    func testAPressRightAfterTheHostMovedAListLightsTheRowUnderItInRustAsInSwift() throws {
        let move: Act = { screen in
            screen.wakeForReading()
            screen.runtime.root.forEachDescendant { if $0.kind == .scroll { $0.settleScroll(at: $0.scrollPosition + 70) } }
            self.press(200)(screen)
        }
        try compareScrolling([wheel(-100), rest, move, rest, rest, release(200), rest, wheel(-20), rest], pictures: [3, 4, 5], held: 9)
    }

    func testANotchOfTheWheelRollsAListInRustAsInSwift() throws {
        func notch(_ count: Double) -> Act { wheel(-120 * count, false) }
        func stopped(_ act: @escaping Act) -> Act { { $0.stopWheel(); act($0) } }
        let read: Act = { $0.wakeForReading() }
        let runs: [[Act]] = [
            joined([notch(1)], rests(24), [press(200), release(200), rest]),
            joined([notch(2), rest, notch(1), rest, notch(1)], rests(24), [notch(3), rest, rest, notch(-1)], rests(24), [press(260), release(260), rest]),
            joined([notch(-1), rest, notch(100)], rests(24), [notch(2)], rests(24), [notch(-1)], rests(24)),
            joined([notch(2)], Array(repeating: read, count: 24), [rest]),
            joined([notch(3)], rests(5), [stopped(press(200)), release(200)], rests(5), [notch(1)], rests(5), [stopped(wheel(-30)), wheel(-20)], rests(5)),
            joined([notch(3)], rests(5), [stopped { $0.key("pagedown", modifiers: 0) }], rests(120), [notch(1)], rests(5), [stopped { $0.cancelScroll() }], rests(5)),
        ]
        for acts in runs { try compareScrolling(acts, stacks: ["VStack(spacing: 3)"], pictures: [2, 4, 7, 9].filter { $0 < acts.count }, held: 20, movesBar: true, rolls: true) }
    }

    func testTheRowUnderARestingPointerLightsWhileAListScrollsInRustAsInSwift() throws {
        let over: Act = { $0.move(CGPoint(x: 150, y: 260), held: false) }
        for look in [##".hoverColor("#00ff00")"##, ##".hoverColor("#00ff00").onHover { if hovering { log = log + "h\(i)," } }"##] {
            try compareScrolling([over, rest, wheel(-120), rest, wheel(-47), wheel(31), lift, glide(-65), glide(-40), rest, press(260), release(260), rest], pictures: Array(3...11), held: 9, look: look)
            try compareScrolling(joined([over, rest, wheel(-240, false)], rests(24), [rest]), stacks: ["VStack(spacing: 3)"], pictures: [4, 6, 9, 14, 20], held: 20, movesBar: true, rolls: true, look: look)
        }
    }

    func testRustReportsRowsThatComeAndGoWithoutScrollingTheSwiftList() throws {
        let check: Act = { screen in
            if screen.drawsRustPage { XCTAssertEqual(screen.runtime.root.firstScrollDescendant?.scrollOffset.y, 0) }
        }
        let look = ##".onAppear { log = log + "a\(i)," }.onDisappear { log = log + "d\(i)," }"##
        try compareScrolling([wheel(-6), check, wheel(-40), check, wheel(-900), check, wheel(600), check, press(240), release(240)], stacks: ["List(spacing: 0)"], pictures: Array(1...9), held: 8, height: "44", look: look)
    }

    func testAppearanceChangesBesideAndInsideStationaryRows() throws {
        let show: Act = { $0.runtime.set("wide", .bool(true)) }, hide: Act = { $0.runtime.set("wide", .bool(false)) }
        let row = ##"if wide { Text("Item").frame(height: 44).onAppear { log = log + "a\(i)," }.onDisappear { log = log + "d\(i)," } } else {"##
        let foot = ##"if wide { Text("Footer").frame(height: 24).onAppear { log = log + "in," }.onDisappear { log = log + "out," } }"##
        try compareScrolling([rest, rest, show, rest, hide, rest], stacks: ["List(spacing: 0)"], pictures: Array(2...5), held: 5, special: row, foot: foot, height: "44")
    }

    func testRowsThatComeAndGoAreHeardWhileAListScrollsInRustAsInSwift() throws {
        let timed: Act = { _ = $0.runtime.handle("timed") }
        let runs: [[Act]] = [
            joined([rest, wheel(-120), rest, wheel(-700), wheel(31), press(260), release(260)], rests(24), [wheel(-900), rest, wheel(400), press(120), release(120), rest]),
            joined([rest, wheel(-60), wheel(-70), lift, glide(-265), glide(-240), glide(-130), timed, glide(-120)], rests(24), [wheel(900), rest]),
            joined([rest, wheel(9), wheel(20), lift], rests(24), [wheel(-300), { $0.key("end", modifiers: 0) }], rests(24), rests(24), [wheel(200), press(200), release(200), rest]),
        ]
        for look in [##".onAppear { log = log + "a\(i)," }.onDisappear { log = log + "d\(i)," }"##, ##".onChange(of: last) { if last == i { log = log + "c\(i)," } }"##] {
            for acts in runs { try compareScrolling(acts, pictures: Array(3...12) + [32, 33, 34], held: 10, look: look) }
        }
    }

    func testRowsStayAboveTheMessageFieldWhenItGrowsAndShrinks() throws {
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(LoomView.makeSurface, { try? Screen($0) }) { LoomView.makeSurface = $0 }
        let heights: [CGFloat] = [60, 106, 36, 0]
        for rows in [3, 20] {
            let source = """
            ScrollView(anchor: .bottom) {
                List(spacing: 0) {
                    for i in range(\(rows)) key i {
                        Text("Message \\(i)").frame(width: 280, height: 40).onTap { emit("open") }
                    }
                }
            }.frame(width: 300, height: 400)
            """
            let document = try LoomCompiler.compile(source)
            func run(_ rust: Bool, _ steps: Int) throws -> Data {
                if !rust && RustHostedPage.rustOnly { return try reference.next(name).picture }
                RustHostedPage.isOn = rust
                let view = LoomView(document: document, frame: CGRect(origin: .zero, size: self.listSize), trust: .app)
                let screen = try XCTUnwrap(view.screen)
                view.setScrollInsets(top: 0, bottom: heights[0])
                let picture = try film(screen, self.listSize, 1, steps: steps) { i in
                    view.setScrollInsets(top: 0, bottom: heights[i + 1])
                }
                XCTAssertEqual(screen.drawsRustPage, rust)
                let last = try XCTUnwrap(screen.accessNodes().first { $0.label == "Message \(rows - 1)" })
                XCTAssertEqual(last.frame.maxY, self.listSize.height - heights[steps])
                XCTAssertEqual(last.frame.height, 40)
                return picture
            }
            for i in heights.indices { XCTAssertEqual(try run(true, i), try run(false, i), "\(rows) rows, step \(i)") }
        }
    }

    func testRowsStayBelowTheBarAsTheNextPageSlidesIn() throws {
        let a = ##"ScrollView { VStack(spacing: 0) { for i in range(20) key i { Text("A \(i)").frame(width: 300, height: 40).background("#dde4ff") } } }"##
        let b = ##"ScrollView { VStack(spacing: 0) { for i in range(20) key i { Text("B \(i)").frame(width: 300, height: 40).background("#ffe4dd") } } }"##
        let heading = #"Text("Title").frame(width: 300, height: 30)"#
        let below = "VStack(spacing: 0) { \(heading)\n\(b).frame(height: 370) }"
        let hidden = "VStack { ScrollView { Text(\"Hidden\") }.hidden(true)\n\(b) }"
        func run(_ rust: Bool, _ steps: Int, _ first: String, _ second: String) throws -> Data {
            if !rust && RustHostedPage.rustOnly { return try reference.next(name).picture }
            RustHostedPage.isOn = rust
            let screen = try open("""
            state page = 0
            Pager(selection: $page) {
                \(first)
                \(second)
            }.frame(width: 300, height: 400)
            """, self.listSize)
            let acts = [wheel(0, dx: -120), wheel(0, dx: -100), lift] + rests(40)
            var time = 0.0
            screen.clock.uptime = { time }
            let picture = try captureData(self.listSize, 1, frame: { scale in
                _ = screen.fitList(in: self.listSize, inset: 50, scale: scale, time: time)
                screen.frame(self.listSize, scale: scale, time: time)
            }, step: { i in
                guard i < steps else { return false }
                time = Double(i + 1) / 60
                acts[i](screen)
                return true
            })
            if steps == 0 || steps == acts.count {
                XCTAssertEqual(screen.drawsRustPage, rust)
                let page = steps == 0 ? first : second
                if page != heading {
                    let label = steps == 0 ? "A 0" : "B 0"
                    XCTAssertEqual(screen.accessNodes().first { $0.label == label }?.frame.minY, page == below ? 30 : 50, "\(rust) \(label)")
                }
            }
            if steps == acts.count { XCTAssertEqual(screen.runtime.value(of: "page"), .int(1)) }
            return picture
        }
        for (first, second) in [(a, b), (a, below), (a, heading), (heading, b), (a, hidden)] {
            for steps in [0, 1, 2, 43] {
                XCTAssertTrue(try run(true, steps, first, second) == run(false, steps, first, second), "\(first) to \(second), step \(steps)")
            }
        }
    }

    func testListsOnPagesThatTurnScrollInRustAndThePagesTurnAsInSwift() throws {
        let list = { (name: String, color: String) in
            "ScrollView { LazyVStack(spacing: 3) { for i in range(200) key i { Text(\"\(name) \\(i)\").frame(width: 280, height: 24 + (i % 5) * 7).background(\"\(color)\").onTap { log = log + \"\(name)\\(i),\" } } } }.frame(width: 300, height: 340)"
        }
        let source = """
        state page = 0
        state log = ""
        on next() { page = page == 0 ? 1 : 0 }
        VStack(spacing: 0) {
            Text(log).frame(width: 300, height: 30)
            Button("Next").frame(width: 300, height: 30).onTap { page = page == 0 ? 1 : 0 }
            Pager(selection: $page) { \(list("a", "#dde4ff"))\n\(list("b", "#ffe4dd")) }.frame(width: 300, height: 340).onChange { log = log + "page," }
        }
        """
        let runs: [[Act]] = [
            joined([rest, wheel(-120), wheel(-60, dx: 3), wheel(-8, dx: -9), press(200), release(200), rest, lift], rests(40), [wheel(0, dx: -90), wheel(-20, dx: -120), rest, lift], rests(40), [wheel(-77), press(300), release(300), lift], rests(40), [wheel(0, dx: 200), lift], rests(40), [press(300), release(300), rest]),
            joined([rest, wheel(-300), lift, rest, press(45), release(45)], rests(40), [wheel(-50), press(200), release(200), lift, rest, { _ = $0.runtime.handle("next") }], rests(40), [press(200), release(200), rest]),
            joined([rest, wheel(0, dx: -60), wheel(-30), wheel(0, dx: -30), rest, lift], rests(40), [wheel(-30), press(200), release(200), rest]),
        ]
        for acts in runs + [Array(runs[0].dropLast(3))] { try compareRun(source, acts, names: ["log", "page"]) }
    }

    func testAViewThatHearsTheWheelBesideAListIsHeardInRustAsInSwift() throws {
        let row = "Text(\"Row \\(i)\").frame(width: 280, height: 24 + (i % 5) * 7).background(\"#dde4ff\").onTap { log = log + \"t\\(i),\" }"
        let source = """
        state log = ""
        state sum = 0
        VStack(spacing: 0) {
            Text("\\(sum) \\(log)").frame(width: 300, height: 100).background("#ffe4dd").onScroll { sum = sum + dy; log = log + phase + "/" + momentumPhase + "," }
            ScrollView { LazyVStack(spacing: 3) { for i in range(200) key i {
                if i % 20 == 19 { Rect().fill("#88cc88").frame(width: 280, height: 60).onScroll { sum = sum + dy; log = log + "r\\(i)" + phase + "," } } else { \(row) }
            } } }.frame(width: 300, height: 300)
        }
        """
        let runs: [[Act]] = [
            joined([rest, wheel(-90), wheel(-60), wheel(-20, at: 50), wheel(-30), lift, rest, wheel(-12, at: 50), wheel(-9, at: 50), wheel(-30), lift, glide(-8), glide(-4)], rests(40), [wheel(-77), press(300), release(300), lift], rests(40)),
            joined([rest, wheel(-3, false), wheel(-40, false, at: 50), wheel(-120, false), press(200), release(200), rest], rests(40), [wheel(-100), lift, glide(-60), glide(-30), wheel(5, at: 50), lift], rests(40)),
            joined([rest, wheel(-470), rest, lift], rests(40), (0 ..< 12).flatMap { [wheel(-9, at: 140 + Double($0) * 20), lift, wheel(-6, false, at: 140 + Double($0) * 20), rest] }, rests(40)),
        ]
        for acts in runs { try compareRun(source, acts, names: ["log", "sum"]) }
    }

    func testTheBoundPlaceOfAListFollowsItsScrollInRustAsInSwift() throws {
        let runs: [[Act]] = [
            joined([rest, wheel(-13), wheel(-45), wheel(-300), press(200), release(200), lift, glide(-60), glide(-30), glide(-8)], rests(40), [wheel(200), press(300), release(300), lift], rests(40)),
            joined([rest, wheel(9), wheel(20), wheel(30), lift], rests(40), [wheel(-3, false), wheel(-120, false), { $0.key("end", modifiers: 0) }], rests(80), [wheel(-20), wheel(60), lift], rests(40)),
        ]
        for rows in ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"] {
            for bound in [("(offset: $y)", ""), ("(offset: $y)", ".onChange { log = log + 1; calls = calls + \"\\(y),\" }"), ("", ".geometry($box)")] {
                let source = """
                state y = 0
                state box = ["y": 0]
                state log = 0
                state calls = ""
                state last = -1
                VStack(spacing: 0) {
                    Text("\\(round(y + box.y)) \\(log) \\(last)").frame(width: 300, height: max(30, 80 - y)).background("#ffe4dd").opacity(clamp(1 - y / 400, 0.3, 1))
                    ScrollView\(bound.0) { \(rows) { for i in range(200) key i { Text("Row \\(i)").frame(width: 280, height: 24 + (i % 5) * 7).background("#dde4ff").onTap { last = i } } } }.frame(width: 300, height: 320)\(bound.1)
                }.frame(width: 300, height: 400, alignment: .top)
                """
                for acts in runs { try compareRun(source, acts, names: ["y", "box", "log", "last", "calls"]) }
            }
        }
    }

    func testAPressOnAPageThatIsOnlyAListKeepsItsPlaceInRustAsInSwift() throws {
        try compareScrolling([wheel(-333), press(200), release(200), rest, wheel(-41), press(120), release(120), rest], pictures: [2, 3, 5, 6], held: 8, alone: true)
    }

    func testAListKeepsItsEndWhenAFieldBelowItGrows() throws {
        let field = """
        for line in range(length(draft)) key line { Rect().fill("#cce8cc").frame(width: 300, height: 20) }
        TextField("Message", text: $draft).frame(width: 300, height: 36)
        """
        let type = type("b"), send: Act = { $0.runtime.set("rows", .list((100..<301).map(Value.int))) }
        let together: Act = { screen in [self.press(385), self.release(385), type].forEach { $0(screen) } }
        try compareScrolling([press(385), release(385), type, rest, type, rest, send, rest, press(200), release(200), press(385), release(385), rest, together, rest, rest], pictures: [], held: 16, foot: field)
    }
    private func type(_ text: String) -> Act { { $0.edit(0, session: 0, range: nil, text: text, selected: nil) } }
    private func key(_ name: String, _ modifiers: UInt32 = 0) -> Act { { $0.key(name, modifiers: modifiers) } }

    private func clickTime(_ id: String, _ part: Int? = nil) -> Act {
        { screen in
            screen.wakeHostedPage()
            guard let e = find(screen, id) else { return XCTFail(id) }
            let frame = part.map { TimeLayout(e, screen.type).fields[$0].frame } ?? CGRect(x: 2, y: 13, width: 4, height: 4)
            screen.click(screen.window(e).apply(CGPoint(x: frame.midX, y: frame.midY)))
        }
    }

    private static func describeEvent(_ name: String, _ args: [Value]) -> String {
        let fields = args.first?.fields.map { $0.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value.text)" }.joined(separator: " ") }
        return " \(name)[\(fields ?? args.first?.text ?? "")]"
    }

    private enum Check { case editing, shakes, code }

    @discardableResult
    private func compareSteps(_ source: String, _ size: CGSize, _ acts: [(name: String, act: Act)], until ends: [Int], checking check: Check = .editing) throws -> [String] {
        func play(rust: Bool, until end: Int) throws -> (log: [String], picture: Data) {
            if !rust && RustHostedPage.rustOnly {
                let frame = try reference.next(name)
                return (try XCTUnwrap(frame.events), frame.picture)
            }
            RustHostedPage.isOn = rust
            let window = TestRenderWindow(), screen = try open(source, size)
            var log: [String] = [], heard = "", beeps = 0, now = 0.0
            window.screen = screen
            if check != .editing { screen.clock.uptime = { 0 } }
            if check != .shakes { screen.hear { heard += Self.describeEvent($0, $1) } }
            switch check {
            case .editing: Screen.copy = { heard += " copied \($0)"; return true }
            case .shakes: Screen.beep = { beeps += 1 }
            case .code: Screen.beep = { heard += " beep" }
            }
            let picture = try captureData(size, frame: { scale in window.perform { screen.frame(size, scale: scale, time: now) } }, step: { step in
                XCTAssertEqual(screen.drawsRustPage, rust, "\(step)")
                if check == .code, step > 0 {
                    let field = window.field
                    log.append("\(acts[step - 1].name): \(screen.runtime.value(of: "note")?.text ?? "") \(screen.editing) \(field?.isSecret == true) \(field?.isSecret == true ? field?.frame ?? .zero : .zero)\(heard)")
                    heard = ""
                }
                let index = check == .shakes ? step / 2 : step
                guard index < end else { return false }
                if check != .editing { now += 0.05 }
                if check == .shakes && step % 2 == 1 {
                    log.append("\(acts[index].name): \(["name", "note", "code"].map { screen.runtime.value(of: $0)?.text ?? "" }) \(screen.editing) \(beeps)")
                } else {
                    window.perform { acts[index].act(screen) }
                    if check == .editing {
                        log.append("\(acts[index].name): \(screen.runtime.value(of: "note")?.text ?? "") \(screen.editing) \(window.field?.isSecret == true)\(heard)")
                        heard = ""
                    }
                }
                return true
            })
            return (log, picture)
        }
        return try ends.reduce([]) { _, end in
            let swift = try play(rust: false, until: end), rust = try play(rust: true, until: end)
            XCTAssertEqual(swift.log, rust.log)
            let message = "the picture after \(acts[end - 1].name)"
            if check == .code {
                let (a, b) = try (XCTUnwrap(TestPNG.decode(swift.picture)), XCTUnwrap(TestPNG.decode(rust.picture)))
                XCTAssertEqual(a.rgba.count, b.rgba.count)
                XCTAssertLessThanOrEqual(zip(a.rgba, b.rgba).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1, message)
            } else {
                XCTAssertEqual(swift.picture, rust.picture, message)
            }
            return swift.log
        }
    }

    func testChosenPeopleScrollLeaveAndClearTheTextInRustAsInSwift() throws {
        let people = (1...40).map { "[\"id\": \($0), \"title\": \"\"]" }.joined(separator: ", ")
        let source = """
        state people = [\(people)]
        state note = ""
        on add() { people = people + [["id": 99, "title": "Added"]] }
        VStack(spacing: 0) {
            TokenField("Find", text: $note, tokens: people, chrome: false).onRemove { people = filter(people, p => p.id != id) }.onChange { emit("typed", newValue) }
            Spacer()
        }
        """
        let acts: [(String, Act)] = [("wheel", wheel(-20, at: 60)), ("cross", { $0.click(CGPoint(x: 28, y: 30)); $0.key("escape", modifiers: 0) }), ("text", { $0.show(["note": .string("bob")]) }), ("add", { $0.send("add") }), ("rest", rest)]
        XCTAssertEqual(try compareSteps(source, CGSize(width: 300, height: 200), acts, until: [1, 2, 5]).last, "rest:  false false typed[]")
    }

    func testADraggedRowIsNotTakenForAClearedField() throws {
        let screen = try open("state people = []\nstate text = \"bob\"\non add() { people = [[\"id\": 1, \"title\": \"Ann\"]] }\nVStack(spacing: 0) { for n in [0, 1, 2] key n { Rect().frame(height: 30) }.onMove {}; TokenField(\"\", text: $text, tokens: people).frame(height: 70) }", CGSize(width: 200, height: 160))
        _ = try film(screen, CGSize(width: 200, height: 160), 1, steps: 40) { step in
            if step == 1 { screen.down(CGPoint(x: 50, y: 15), button: 0, clicks: 1, modifiers: 0) }
            if (2...16).contains(step) { screen.move(CGPoint(x: 50, y: 15 + Double(step) * 2), held: true) }
            if step == 18 { screen.up(CGPoint(x: 50, y: 47), button: 0, clicks: 1, modifiers: 0) }
            if step == 36 { screen.send("add") }
            if [16, 35, 38].contains(step) { XCTAssertEqual([screen.hostedPage?.hasRow, screen.hostedPage?.clearsTokens], [step == 16, false], "\(step)") }
        }
        XCTAssertEqual(screen.runtime.value(of: "text"), .string(""))
    }

    func testATimePickerTakesClicksDigitsTabAndEscapeAsInSwift() throws {
        let source = """
        state time = ["hours": 9, "minutes": 5, "seconds": 7]
        state note = ""
        VStack(spacing: 0, alignment: .leading) {
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            TimePicker(time: time).frame(width: 120, height: 30).onChange { emit("time", newValue); time = newValue }.id("time")
            TimePicker(time: ["hours": 1, "minutes": 2]).frame(width: 120, height: 30).onChange { emit("kept", newValue) }.id("kept")
            TimePicker(time: time).disabled(true).frame(width: 120, height: 30).id("off")
        }
        """
        let size = CGSize(width: 200, height: 120)
        let acts: [(String, Act)] = [
            ("beside the digits", clickTime("time")), ("nothing is chosen", type("1")), ("minutes", clickTime("time", 1)), ("3", type("3")), ("38", type("8")), ("letter", type("x")),
            ("seconds", type("4")), ("still", clickTime("time")), ("left", key("left", 0)), ("right", key("right", 0)), ("up", key("up", 0)), ("tab out", key("tab", 0)), ("kept", type("2")),
            ("kept again", type("3")), ("tab", key("tab", 0)), ("tab back", key("tab", 1)), ("into the time", key("tab", 1)), ("hours", type("2")), ("23", type("9")),
            ("field", clickTime("note")), ("field text", type("ab")), ("beside again", clickTime("time")), ("still the field", type("c")), ("hours again", clickTime("time", 0)), ("off", clickTime("off", 0)), ("after off", type("7")), ("chosen", clickTime("time", 2)),
            ("escape", key("escape", 0)), ("gone", type("5")),
        ]
        try compareSteps(source, size, acts, until: [1, 3, 5, 9, 12, 14, 17, 19, 21, 23, 25, acts.count])
    }

    func testAKeyEntryTellsItsDocumentTheSameAsInSwift() throws {
        let source = """
        state amount = "12.5"
        state note = ""
        VStack(spacing: 0, alignment: .leading) {
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            if amount == "12.57" { TextField("Late", text: $note).frame(width: 120, height: 30) }
            KeyEntry(text: amount, selection: [1, 3]).frame(width: 120, height: 30).id("entry")
                .onChange { emit("edit", newValue); if newValue.kind == "insert" { amount = amount + newValue.text } }.onTap { emit("submit", amount) }
            KeyEntry(text: "9", selection: [0, 1]).disabled(true).frame(width: 120, height: 30).onChange { emit("off", newValue) }.id("off")
            Text(amount)
        }
        """
        let size = CGSize(width: 200, height: 180)
        func at(_ id: String, _ x: CGFloat, _ act: @escaping (Screen, CGPoint) -> Void) -> Act {
            { screen in
                screen.wakeHostedPage()
                guard let e = find(screen, id) else { return XCTFail(id) }
                act(screen, screen.window(e).apply(CGPoint(x: x, y: 12)))
            }
        }
        func click(_ id: String, clicks: Int = 1, modifiers: UInt32 = 0) -> Act { at(id, 20) { $0.click($1, clicks: clicks, modifiers: modifiers) } }
        let paste: (String) -> Act = { text in { $0.paste(text) } }
        let drag = at("entry", 30) { screen, p in
            screen.down(p, button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: p.x + 25, y: p.y), held: true, modifiers: 1)
            screen.up(CGPoint(x: p.x + 25, y: p.y), button: 0, clicks: 1, modifiers: 1)
        }
        let acts: [(String, Act)] = [
            ("nothing", type("1")), ("click", click("entry")), ("twice", click("entry", clicks: 2)), ("shift", click("entry", modifiers: 1)), ("drag", drag),
            ("backspace", key("backspace", 0)), ("to the start", key("backspace", 4)), ("delete", key("delete", 0)), ("left", key("left", 1)), ("far right", key("right", 4)),
            ("up", key("up", 0)), ("end", key("end", 1)), ("all", key("a", 16)), ("copy", key("c", 16)), ("cut", key("x", 16)), ("undo", key("z", 16)),
            ("7", type("7")), ("8", type("8")), ("paste", paste("40 000")), ("enter", key("enter", 0)), ("off", click("off")), ("not off", type("5")),
            ("back", click("entry")), ("tab", key("tab", 0)), ("after tab", type("ab")), ("shift tab", key("tab", 1)), ("there", type("6")), ("note", click("note")), ("text", type("c")),
            ("again", click("entry")), ("escape", key("escape", 0)), ("gone", type("5")),
        ]
        try compareSteps(source, size, acts, until: [2, 17, 18, 25, acts.count])
    }

    func testTheAppMovesTheCursorAndShakesAsInSwift() throws {
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        hold(Screen.beep, Screen.beep) { Screen.beep = $0 }
        let source = """
        state name = "abc"
        state note = ""
        state code = "1"
        state open = false
        VStack(spacing: 0, alignment: .leading) {
            TextField("Off").disabled(true).frame(width: 120, height: 30).id("off")
            HStack { TextField("Name", text: $name).frame(width: 120, height: 30) }.id("row")
            if open { TextField("Note", text: $note).frame(width: 120, height: 30).id("note") }
            CodeField(count: 3, code: $code).frame(width: 220, height: 50).id("code")
            Text("Title").id("title")
        }
        """
        let size = CGSize(width: 240, height: 180)
        let type: (String) -> Act = { text in { $0.edit(0, session: 0, range: nil, text: text, selected: nil) } }
        let want: (String, Bool) -> Act = { id, all in { $0.wantFocus(id, selectAll: all) } }
        let shake: (String, Bool, Bool) -> Act = { id, whole, silent in { $0.wantShake(id, whole: whole, silent: silent) } }
        let open: Act = { screen in screen.change(0) { $0.set("open", .bool(true)) }; screen.wantFocus("note", selectAll: false) }
        let acts: [(String, Act)] = [
            ("first field", { $0.wantFirstField() }), ("typed", type("d")), ("missing", want("gone", false)), ("still typed", type("e")), ("all", want("row", true)), ("over all", type("f")),
            ("shaken field", shake("row", false, false)), ("over the shaken", type("g")), ("quiet shake", shake("row", false, true)), ("after it", type("h")), ("end", { $0.endEditing() }), ("nowhere", type("i")),
            ("opens", open), ("into the new", type("j")), ("whole", shake("title", true, false)), ("off", want("off", false)), ("the new still", type("k")), ("empty cell", shake("code", false, true)), ("digit", type("5")),
            ("shaken code", shake("code", false, false)), ("last digit", type("6")), ("full code", shake("code", false, true)), ("unfocus", { $0.unfocus() }), ("nothing", type("7")), ("unknown", shake("gone", false, false)), ("again", want("note", false)), ("the end", type("l")),
        ]
        try compareSteps(source, size, acts, until: [1, 5, 7, 9, 11, 13, 15, 18, 20, 23, acts.count], checking: .shakes)
    }

    func testACodeFieldTakesDigitsKeysAndPastesAsInSwift() throws {
        hold(Screen.beep, Screen.beep) { Screen.beep = $0 }
        let source = """
        state code = "12"
        state note = ""
        state locked = false
        VStack(spacing: 0, alignment: .leading) {
            CodeField(count: 4, code: $code).disabled(locked).frame(width: 220, height: 50).id("code")
                .onChange { emit("edit", newValue); if newValue.code == "9999" { code = "" }; if newValue.code == "7777" { locked = true } }.onTap { emit("submit", code) }
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            CodeField(count: 3).frame(width: 220, height: 50).id("own").onTap { emit("own", "") }
        }
        """
        let size = CGSize(width: 240, height: 150)
        func click(_ id: String, _ cell: Int) -> Act {
            { screen in
                screen.wakeHostedPage()
                guard let e = find(screen, id) else { return XCTFail(id) }
                let frame = LoomCodeCells(count: id == "code" ? 4 : 3, in: e.frame.size).frame(max(0, cell))
                screen.click(screen.window(e).apply(CGPoint(x: cell < 0 ? frame.minX - 4 : frame.midX, y: frame.midY)))
            }
        }
        let paste: (String) -> Act = { text in { $0.paste(text) } }
        let acts: [(String, Act)] = [
            ("beside", click("code", -1)), ("nothing", type("1")), ("second", click("code", 1)), ("back", key("backspace", 0)), ("right", key("right", 0)), ("right again", key("right", 0)),
            ("7", type("7")), ("letter", type("x")), ("return", key("enter", 0)), ("hole", type("5")), ("last", type("6")), ("right to the start", key("right", 0)), ("left to the end", key("left", 0)),
            ("tab", key("tab", 0)), ("shift tab", key("tab", 1)), ("up", key("up", 0)), ("all", key("a", 16)), ("delete", key("backspace", 0)), ("note", click("note", 0)), ("text", type("ab")),
            ("shift tab in", key("tab", 1)), ("short paste", paste("12")), ("paste", paste("code 3 4 5 6")), ("cleared", paste("9999")), ("after", type("8")), ("beside again", click("code", -1)), ("still", type("1")),
            ("own", click("own", 2)), ("own digit", type("4")), ("own return", key("enter", 0)), ("own rest", type("23")), ("own gone", key("escape", 0)), ("gone", type("5")),
            ("locks", click("code", 0)), ("locked", paste("7777")), ("locked digit", type("1")), ("locked key", key("backspace", 0)), ("locked cell", click("code", 2)), ("locked tab", key("tab", 0)), ("note again", type("c")),
        ]
        try compareSteps(source, size, acts, until: [3, 4, 8, 9, 11, 13, 16, 19, 23, 25, 29, 30, 32, 35, 38, acts.count], checking: .code)
    }

    func testATimePickerThatPutsAnotherOneAboveItselfKeepsItsDigits() throws {
        let source = """
        state time = ["hours": 1, "minutes": 5]
        VStack(spacing: 0, alignment: .leading) {
            if time.hours > 1 { TimePicker(time: ["hours": 1, "minutes": 2]).frame(width: 120, height: 30).onChange { emit("above", newValue) } }
            TimePicker(time: time).frame(width: 120, height: 30).onChange { emit("time", newValue); time = newValue }.id("time")
        }
        """
        let log = try compareSteps(source, CGSize(width: 200, height: 80), [("hours", clickTime("time", 0)), ("2", type("2")), ("3", type("3"))], until: [3])
        XCTAssertEqual(log.flatMap { $0.split(separator: " ").filter { $0.contains("[") } }, ["time[hours=2", "time[hours=23"])
    }

    func testATextWithoutABindingStaysWhenThePageGoesBackToRust() throws {
        for search in ["Spacer()", "SearchField(\"Find\").frame(width: 200, height: 40)", "SearchField(\"Find\").frame(width: 200, height: 40).id(\"find\")"] {
            try compare(search) { rust in
                let screen = try open("VStack(spacing: 0) { TextField(\"Name\").frame(width: 200, height: 40).id(\"name\"); \(search); Spacer() }.frame(height: 240)", size)
                var told: [String] = []
                screen.typed = { told.append("\($0) \($1) \($2)") }
                let picture = try pictureData(screen, steps: [.click(200, 20), .type("abc"), .wait(1), .click(200, 60), .type("de"), .wait(1), .click(20, 220), .wait(1)])
                XCTAssertEqual(screen.drawsRustPage, rust)
                XCTAssertEqual(told.first { $0.contains("abc") }, "name abc 3")
                XCTAssertEqual(screen.text("name").prefix(3), "abc")
                return (picture, [], 0)
            }
        }
    }

    func testAPageThatGoesBackToSwiftKeepsThePulledListAndTheScrollBar() throws {
        let back: Act = { $0.scrollActions.glide($0.runtime.root, by: -$0.runtime.root.scrollPosition, animated: true, in: $0) }
        try compareScrolling([wheel(-90), rest, back, rest, rest, wheel(-60), rest], pictures: [3, 4, 5], held: 2)
        try compareScrolling([wheel(-90), wheel(90), wheel(120), back, rest, rest, rest], pictures: [4, 5], held: 2)
    }

    private func compareProfile(_ acts: [Act], pictures: [Int], held least: Int, avatar: String = ".cornerRadius(40)", paths: Bool = true, barLags: Int? = nil, line: UInt = #line) throws {
        let whole = """
        state taps = 0
        state log = ""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().fill("#e8e8f8").frame(width: 300, height: 180)
                    for i in range(60) key i { Text("Row \\(i)").padding(6).frame(width: 300, height: 30).background(i % 2 == 0 ? "#dde4ff" : "#ffeedd").onTap { log = log + "\\(i)," } }
                }
            }.frame(width: 300, height: 400)
            Rect().fill("#4080ff").frame(width: 80, height: 80)\(avatar).offset(x: 110, y: 60)
                .scrollPath(offset: 0, at: [-300, 0, 150], x: [90, 110, 12], y: [80, 60, 8], scale: [1.5, 1, 0.4], opacity: [1, 1, 0.5]).onTap { taps = taps + 1 }
            for k in range(3) key k {
                Circle().fill("#ff8800").frame(width: 14, height: 14).offset(x: 60 + k * 70, y: 150)
                    .scrollPath(offset: 0, at: [0, 100], x: [60 + k * 70, 150], y: [150, 20 + k * 6], opacity: [1, 0])
            }
        }
        """
        let source = paths ? whole : whole.replacingOccurrences(of: #"\.scrollPath\([^)]*\)"#, with: "", options: .regularExpression)
        for steps in pictures + [acts.count] {
            let (rust, swift) = try playLists(source, acts, ["taps", "log"], [:], steps: steps, held: least, line: line)
            XCTAssertEqual(rust.values, swift.values, "\(avatar) \(steps)", line: line)
            for (step, pair) in zip(rust.offsets, swift.offsets).enumerated() { XCTAssertEqual(pair.0, pair.1, accuracy: 0.01, "\(avatar) \(steps) step \(step)", line: line) }
            // The first frame of a pull draws the scroll bar (columns 295 to 297, rows 0 to 80) differently in Rust and in Swift. It does so
            // on a page without scrollPath too, so that frame is compared without the bar and every other frame in full.
            if steps == barLags { XCTAssertEqual(try beside(rust.picture), try beside(swift.picture), "\(avatar) \(steps)", line: line) }
            else { XCTAssertTrue(rust.picture == swift.picture, "\(avatar) \(steps)", line: line) }
        }
    }

    func testAProfileWhoseAvatarAndOrbitFollowTheListScrollsAndGlidesInRustAsInSwift() throws {
        try compareProfile(joined([rest, wheel(-30), wheel(-45), wheel(-60), rest, wheel(-400), wheel(-2000), rest, wheel(500), wheel(900), rest], rests(40),
            [wheel(-70), wheel(-50), lift, glide(-65), glide(-50), glide(-40), glide(-30)], rests(40)), pictures: [2, 3, 4, 5, 8, 11, 12, 20], held: 50)
    }

    func testAProfilePulledPastTheTopStretchesTheAvatarInRustAsInSwift() throws {
        try compareProfile(joined([rest, wheel(9), wheel(20), wheel(25), rest, lift], rests(20), [wheel(-40), wheel(30), wheel(60), wheel(40), lift], rests(20)), pictures: [2, 3, 4, 5, 6, 10, 26, 30], held: 40, barLags: 2)
    }

    func testAPressOnTheAvatarHalfWayDownItsPathHitsItWhereRustDrawsIt() throws {
        func tap(_ x: Double, _ y: Double) -> [Act] { [{ $0.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }, { $0.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }, rest] }
        // The avatar rests at 110, 60 (80 wide); at offset 75 it sits at 61, 34 and 0.7 of its size.
        for avatar in ["", ".cornerRadius(40)"] { try compareProfile(joined(tap(150, 100), [wheel(-75)], rests(20), tap(150, 100), tap(89, 62), tap(150, 100), [wheel(-200)], rests(20), tap(40, 20), tap(150, 200), [wheel(300)], rests(20), tap(150, 100)), pictures: [3, 5, 24, 28, 32, 35], held: 60, avatar: avatar) }
    }

    func testAListGlidesInRustAsInSwiftAndStopsAtAPressAndAtItsEnd() throws {
        let acts = joined([wheel(-60), wheel(-70), lift, glide(-65), glide(-50), press(200), release(200), rest, wheel(-900), lift, glide(300), glide(400), glide(400), glide(100)], rests(50), [press(200), release(200), wheel(-20), lift, glide(-20), rest])
        try compareScrolling(acts, pictures: [5, 6, 7, 14, 17], held: 60)
    }

    func testRowsInsertedAboveKeepThePlaceOfAListInRustAsInSwift() throws {
        for count in [1, 20] {
            let insert: Act = { $0.runtime.set("rows", .list((100 - count..<300).map(Value.int))) }
            try compareScrolling([wheel(-900), rest, insert, rest, press(200), release(200), wheel(-40), press(260), release(260), rest], pictures: [3, 4], held: 8)
            try compareScrolling([wheel(-200), wheel(200), wheel(60), insert, rest, wheel(-90), press(200), release(200), rest], pictures: [3, 4], held: 8)
            try compareScrolling([wheel(-900), { _ = $0.lift() }, glide(-60), insert, glide(-50), glide(-40), press(200), release(200), rest], pictures: [4, 5], held: 8)
        }
    }

    private func compareKeys(_ source: String, _ acts: [Act], rightToLeft: Bool = false, line: UInt = #line) throws {
        for steps in 1 ... acts.count {
            let shown: [(Data, Value?)] = try [true, false].map { rust in
                if !rust && RustHostedPage.rustOnly {
                    let frame = try reference.next(name)
                    return (frame.picture, try frame.singleValue())
                }
                RustHostedPage.isOn = rust
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
                let picture = try film(screen, size, 1, steps: steps) { step in
                    XCTAssertEqual(screen.drawsRustPage, rust, "\(steps) \(step) \(screen.fallbackReason ?? "")", line: line)
                    acts[step](screen)
                }
                return (picture, screen.runtime.value(of: "log"))
            }
            XCTAssertEqual(shown[0].1, shown[1].1, "\(steps)", line: line)
            XCTAssertTrue(shown[0].0 == shown[1].0, "\(steps)", line: line)
        }
    }
    private func call(_ name: String) -> Act { { _ = $0.runtime.handle(name) } }
    private func click(_ x: CGFloat, _ y: CGFloat) -> Act { { $0.click(CGPoint(x: x, y: y)) } }

    func testTheRingOfTheKeyboardFocusIsDrawnByRustAsInSwift() throws {
        let page = """
        state log = ""
        state on = false
        state level = 0.4
        state shows = true
        state off = false
        on hide() { shows = !shows }
        on lock() { off = !off }
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Text("Round").padding(8).background("#ffcc88").cornerRadius(12).onTap { log = log + "r" }
                if shows { Text("Leaves").padding(8).background("#88ccff").onTap { log = log + "l"; shows = false } }
                Text("Locks").padding(8).background("#ccff88").disabled(off).onTap { log = log + "k" }
            }
            Toggle(on).onTap { on = !on; log = log + "t" }
            Slider(value: $level).frame(width: 200, height: 20)
            Text(log).frame(width: 300, height: 20)
        }
        """
        let tab = key("tab"), back = key("tab", 1)
        for rightToLeft in [false, true] {
            try compareKeys(page, [
                rest, tab, rest, key("space"), tab, rest, key("enter"), rest, tab, tab, key("space"), rest, tab, key("right"), key("right"), rest,
                back, back, call("lock"), rest, tab, back, back, call("hide"), tab, rest, call("hide"), rest, tab, key("escape"), rest, tab, click(200, 230), rest, tab, rest,
            ], rightToLeft: rightToLeft)
        }
    }

    func testTheFocusMovesAListThatRustScrolls() throws {
        for rows in ["LazyVStack(spacing: 6)", "VStack(spacing: 6)"] {
            let page = """
            state log = ""
            state rows = range(40)
            on more() { rows = [100, 101, 102] + rows }
            VStack(spacing: 0) {
                Text(log).frame(width: 300, height: 30)
                ScrollView { \(rows) { for i in rows key i { Text("Row \\(i)").frame(width: 280, height: 24 + (i % 5) * 7).background("#dde4ff").onTap { log = log + "\\(i)," } } } }.frame(width: 300, height: 200)
            }
            """
            let tabs = Array(repeating: key("tab"), count: 9), backs = Array(repeating: key("tab", 1), count: 4)
            let turn: (Double) -> Act = { dy in { _ = $0.scroll(CGPoint(x: 200, y: 150), dx: 0, dy: dy, precise: true) } }
            try compareKeys(page, joined([rest], tabs, [key("enter"), rest, turn(-60), turn(-90), rest, key("enter"), key("tab"), rest, turn(40)], backs, [key("space"), call("more"), rest, key("tab"), rest, click(200, 120), rest] + (rows.hasPrefix("Lazy") ? [] : [key("tab"), rest])))
        }
    }

    func testAPressOnAFieldOfARustPageTakesTheFocusFromAButton() throws {
        let page = """
        state log = ""
        state draft = "Hello"
        VStack(spacing: 10) {
            Text("Button").padding(8).background("#ffcc88").onTap { log = log + "b" }
            TextField("Message", text: $draft).frame(width: 300, height: 36)
            TimePicker(time: ["hours": 9, "minutes": 30]).frame(width: 120, height: 30)
            Text(log + draft).frame(width: 300, height: 20)
        }
        """
        let type: Act = { $0.edit(0, session: 0, range: nil, text: "x", selected: nil) }
        try compareKeys(page, [rest, click(200, 107), { XCTAssertTrue($0.editing) }, type, rest])
        try compareKeys(page, [rest, key("tab"), rest, key("space"), click(200, 107), rest, type, rest, type, rest])
        try compareKeys(page, [rest, key("tab"), rest, click(180, 150), rest, rest])
    }

    func testRowsThatTheHostPreparesStayWhileAListScrollsInRustAsInSwiftAndAreGivenBack() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("ready", ["row"], access: .app, summary: "")])]).merged(with: .standard)
        var ready: [Value: LoomLazyRowLifetime] = [:], held = 0, most = 0, early = 0
        libraries.implement("app.ready") { early += ready[$0[0]] == nil ? 1 : 0; return .bool(ready[$0[0]] != nil) }
        let source = """
        import app
        state rows = []
        ScrollView { LazyVStack(spacing: 3) { for i in rows key i { Text("Row \\(i)").frame(width: 280, height: 24 + (i % 5) * 7).background(app.ready(i) ? "#dde4ff" : "#ff0000") } } }.frame(width: 300, height: 400)
        """
        let add: Act = { $0.runtime.set("rows", .list((60 ..< 300).map(Value.int))) }, down = Array(repeating: wheel(-300), count: 9), up = Array(repeating: wheel(300), count: 9)
        try compareRun(source, joined(down, up, down, [add, rest], up, up, rests(3)), names: [], state: ["rows": .list((100 ..< 300).map(Value.int))], pictures: [2, 9, 12, 18, 25, 29, 33], held: 30, libraries: libraries) { screen in
            (ready, held) = ([:], 0)
            XCTAssertTrue(screen.runtime.bindLazyRowResources(to: try XCTUnwrap(screen.runtime.lazyForEaches.first), prepare: { row, _ in
                (ready[row.key], held, most) = (row, held + 1, RustHostedPage.isOn ? max(most, held + 1) : most)
            }, retire: { row in (ready[row.key], held) = (ready[row.key] == row ? nil : ready[row.key], held - 1) }))
        }
        XCTAssertEqual(early, 0)
        XCTAssertLessThan(most, 100)
    }
}
#endif

import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomDesktop
@testable import LoomRenderer
import LoomUI
import XCTest

final class DocumentHostTests: ScreenTestCase {
    func testAHostUpdatesTheMountedDocumentAndReportsTheCurrentViewport() throws {
        let screen = try make("""
        state title = "Before"
        VStack { Text(title).id("title") }
        """, size: CGSize(width: 300, height: 100))
        let host: any LoomDocumentHost = screen
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(host.bounds.size, screen.initialSize)
        host.runtime.set("title", .string("After"))
        host.updateNow()
        let resized = CGSize(width: 400, height: 160)
        screen.frame(resized, scale: 1, time: 1)
        XCTAssertEqual(host.bounds.size, resized)
        XCTAssertEqual(screen.element(withId: "title")?.style.text, "After")
    }

    func testASourceCanReadItsOwnDocumentWhenTheScreenOpens() throws {
        let library = LoomLibrary(name: "signup", summary: "", functions: [
            LoomFunction("preview", [], kind: .source, access: .public, summary: "")
        ])
        let libraries = LoomLibraries([library])
        var starts = 0
        libraries.implementSource("signup.preview") { _, call, update in
            starts += 1
            if starts == 1, let host = call.origin as? any LoomDocumentHost {
                update(host.runtime.value(of: "photo") ?? .null)
            }
            return {}
        }
        let document = try LoomCompiler.compile("""
        import signup
        state photo = "draft"
        state preview = "" from signup.preview()
        Text(preview)
        """, libraries: libraries)
        let fixture = Screen.Fixture(document: document, scenario: Scenario(), registry: libraries, libraries: { $0 }, prepare: { _ in })
        let screen = try Screen(Options(["signup.loom"]), fixture: fixture)
        XCTAssertEqual(screen.runtime.value(of: "preview"), .string("draft"))
        XCTAssertEqual(starts, 1)
    }

    func testSecretInputCanBeFilledAndSubmittedByTheHostOrTheKeyboard() throws {
        let screen = try make("""
        state edits = []
        VStack {
            TextField("Password").secure(true).secretField("password").id("entry")
                .onChange { edits = edits + [newValue] }
        }
        """, size: CGSize(width: 300, height: 100))
        let host: any LoomSecretFieldHost = screen
        let field = host.secretField("password")
        var attachments = 0, submissions: [String] = [], legacy: [String] = []
        field.onAttach = { attachments += 1 }
        field.onSubmit = { submissions.append($0) }
        screen.submitted = { legacy.append("\($0) \($1)") }
        XCTAssertFalse(field.isAttached)
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(host.secretField("password") === field)
        XCTAssertTrue(field.isAttached)
        field.set("draft")
        XCTAssertTrue(field.focus())
        field.submit()
        field.clear()
        XCTAssertEqual(field.text, "")
        XCTAssertEqual(host.runtime.value(of: "edits"), .list([]))
        screen.type("typed")
        screen.key("enter", modifiers: 0)
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertEqual(attachments, 1)
        XCTAssertEqual(field.text, "typed")
        XCTAssertEqual(submissions, ["draft", "typed"])
        XCTAssertEqual(legacy, ["password draft", "password typed"])
        XCTAssertEqual(host.runtime.value(of: "edits"), .list([.record(["kind": .string("type"), "length": .int(5)])]))
    }

    private func staged(_ source: String) throws -> (stage: DesktopStage, view: LoomView, draw: () -> Void) {
        let drew = Desktop.drawsFrames, before = LoomView.makeSurface, window = LoomViewWindow(size: CGSize(width: 300, height: 100))
        addTeardownBlock { (LoomView.makeSurface, Desktop.drawsFrames) = (before, drew) }
        prepareDesktopText()
        DesktopStage.install()
        Desktop.drawsFrames = true
        let stage = try DesktopStage(window, title: "Fields")
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let draw = {
            for _ in 0 ..< 3 {
                stage.draw(in: window.root.frame.size)
            }
        }
        draw()
        return (stage, view, draw)
    }

    func testAFieldTheHostBringsTakesTheInputOfItsName() throws {
        let source = #"VStack { TextField("Password").secure(true).secretField("password").id("entry") }"#
        let (stage, view, draw) = try staged(source)
        defer { withExtendedLifetime(stage) {} }
        let early = LoomSecretField(), late = LoomSecretField()
        var attachments = 0, submissions: [String] = []
        early.onAttach = { [weak early] in early?.set("saved") }
        late.onAttach = { attachments += 1 }
        late.onSubmit = { submissions.append($0) }
        view.bindSecretField("password", early)
        XCTAssertEqual(early.text, "saved")
        view.bindSecretField("password", late)
        XCTAssertFalse(early.isAttached)
        XCTAssertTrue(view.secretField("password") === late)
        XCTAssertEqual(late.text, "saved")
        view.bindSecretField("password", late)
        XCTAssertEqual(attachments, 1)
        late.submit()
        XCTAssertEqual(submissions, ["saved"])
        view.bindSecretField("", early)
        XCTAssertFalse(early.isAttached)
        view.update(context: view.context, document: try LoomCompiler.compile(source + "\n"))
        view.update(context: view.context, document: try LoomCompiler.compile("state step = 2\n" + source))
        draw()
        XCTAssertTrue(view.secretField("password") === late)
        XCTAssertTrue(late.isAttached)
        XCTAssertEqual(late.text, "")
    }

    func testTheHostOpensFillsAndClosesTheSearchOfADocument() throws {
        let (stage, view, _) = try staged("""
        state query = ""
        VStack {
            SearchField("Search", text: $query).id("search")
            TextField("Name").id("name")
        }
        """)
        let window = try XCTUnwrap(view.window)
        defer { withExtendedLifetime(stage) {} }
        XCTAssertNil(view.searchField(for: try XCTUnwrap(view.element(id: "name"))))
        let element = try XCTUnwrap(view.element(id: "search")), field = try XCTUnwrap(view.searchField(for: element))
        XCTAssertTrue(view.searchField(for: element) === field)
        XCTAssertEqual(field.state, .none)
        XCTAssertFalse(field.isResponder)
        field.change(state: .focus, animated: false)
        XCTAssertEqual(field.state, .focus)
        XCTAssertTrue(field.isResponder)
        XCTAssertTrue(field.window === window)
        XCTAssertNotNil(field.textInput)
        field.setString("new \nyork ")
        XCTAssertEqual(field.query, "new york")
        XCTAssertEqual(view.runtime.value(of: "query"), .string("new york"))
        try XCTUnwrap(view.surface as? Screen).unfocus()
        XCTAssertFalse(field.isResponder)
        XCTAssertEqual(field.state, .focus)
        field.setString("york")
        XCTAssertEqual(field.query, "york")
        field.cancel(true)
        XCTAssertEqual(field.state, .none)
        XCTAssertEqual(field.query, "")
        XCTAssertEqual(view.runtime.value(of: "query"), .string(""))
        field.focus()
        field.setString("again")
        field.cancelSearch()
        XCTAssertEqual(field.state, .focus)
        field.cancelSearch()
        XCTAssertEqual(field.state, .none)
        XCTAssertFalse(field.isResponder)
    }

    func testCodeBindingLosesTheOldValueAndReattachesOnlyToASecretField() throws {
        let screen = try make("""
        state shown = true
        VStack {
            if shown {
                CodeField(count: 4).secretField("code").id("entry").frame(width: 204, height: 40)
            } else {
                TextField("Name").id("code")
            }
        }
        """, size: CGSize(width: 300, height: 100))
        let host: any LoomSecretFieldHost = screen
        let field = host.secretField("code")
        var attachments = 0, submissions: [String] = []
        field.onAttach = { attachments += 1 }
        field.onSubmit = { submissions.append($0) }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        field.set("1234")
        field.submit()
        XCTAssertEqual(submissions, ["1234"])
        host.runtime.set("shown", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertFalse(field.focus())
        XCTAssertEqual(field.text, "")
        field.set("9876")
        field.submit()
        XCTAssertEqual(screen.text("code"), "")
        host.runtime.set("shown", .bool(true))
        screen.frame(screen.initialSize, scale: 1, time: 2)
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(attachments, 2)
        XCTAssertEqual(field.text, "")
        XCTAssertTrue(field.focus())
        screen.type("5678")
        XCTAssertEqual(submissions, ["1234", "5678"])
    }

    func testBindingAfterLayoutDoesNotKeepTheScreenAlive() throws {
        let document = try LoomCompiler.compile(#"VStack { TextField("Password").secretField("password") }"#)
        weak var mounted: Screen?
        var field: LoomSecretField?
        do {
            let screen = try Screen(document: document, title: "", size: CGSize(width: 300, height: 100), state: [:])
            mounted = screen
            screen.frame(screen.initialSize, scale: 1, time: 0)
            field = screen.secretField("password")
            XCTAssertTrue(try XCTUnwrap(field).isAttached)
            field?.set("temporary")
            XCTAssertEqual(field?.text, "temporary")
        }
        XCTAssertNil(mounted)
        let released = try XCTUnwrap(field)
        XCTAssertFalse(released.isAttached)
        XCTAssertFalse(released.focus())
        XCTAssertEqual(released.text, "")
    }

    func testSecretAndOrdinaryFieldsWithTheSameNameStaySeparateInEitherOrder() throws {
        let secret = #"TextField("Password").secure(true).secretField("password").id("entry")"#
        let ordinary = #"TextField("Nonsecret").id("password")"#
        for fields in [[secret, ordinary], [ordinary, secret]] {
            let screen = try make("VStack {\n" + fields.joined(separator: "\n") + "\n}", size: CGSize(width: 300, height: 100))
            let host: any LoomSecretFieldHost = screen
            let field = host.secretField("password")
            var submissions: [String] = []
            field.onSubmit = { submissions.append($0) }
            screen.frame(screen.initialSize, scale: 1, time: 0)
            XCTAssertTrue(field.focus())
            field.set("Synthetic-1a2b")
            field.submit()
            screen.frame(screen.initialSize, scale: 1, time: 1)
            XCTAssertEqual(submissions, ["Synthetic-1a2b"])
            XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Password")
            XCTAssertEqual(screen.accessNodes().map(\.value), ["", ""])
            screen.setText("password", "Legacy")
            screen.submit("password")
            screen.frame(screen.initialSize, scale: 1, time: 2)
            XCTAssertEqual(submissions, ["Synthetic-1a2b", "Legacy"])
            XCTAssertEqual(screen.accessNodes().map(\.value), ["", ""])
        }
    }

    func testHostCodeInputNormalizesDigitsAndSubmitsOnlyACompleteCode() throws {
        let screen = try make(#"VStack { CodeField(count: 4).secretField("code") }"#, size: CGSize(width: 300, height: 100))
        let field = screen.secretField("code")
        var submissions: [String] = []
        field.onSubmit = { submissions.append($0) }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        field.set("1a2b")
        field.submit()
        XCTAssertEqual(field.text, "12")
        XCTAssertTrue(submissions.isEmpty)
        field.set("١٢3456789")
        XCTAssertEqual(field.text, "1234")
        field.submit()
        XCTAssertEqual(submissions, ["1234"])
    }

    private func hideTypedSecret(_ screen: Screen) throws -> LoomSecretField {
        let field = screen.secretField("key")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(field.focus())
        field.set("Synthetic")
        screen.runtime.set("hidden", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertEqual(screen.accessNodes().first?.value, "")
        return field
    }

    func testChangingAFieldsRoleDoesNotExposeThePreviousValue() throws {
        let screen = try make("""
        state hidden = true
        VStack { TextField("Input").secretField(hidden ? "key" : "").id("key") }
        """, size: CGSize(width: 300, height: 100))
        let field = try hideTypedSecret(screen)
        XCTAssertTrue(screen.focus(on: "key"))
        screen.type("Public")
        screen.runtime.set("hidden", .bool(true))
        screen.frame(screen.initialSize, scale: 1, time: 2)
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(field.text, "")
        field.set("Second")
        screen.runtime.set("hidden", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 3)
        XCTAssertEqual(screen.accessNodes().first?.value, "Public")
    }

    func testAFieldRequestedDuringAttachmentIsReadyInTheSameFrame() throws {
        let screen = try make("""
        VStack {
            TextField("First").secretField("a")
            TextField("Second").secretField("b")
        }
        """, size: CGSize(width: 300, height: 100))
        let first = screen.secretField("a")
        var second: LoomSecretField?
        var calls = 0
        first.onAttach = { [weak screen] in
            calls += 1
            second = screen?.secretField("b")
            second?.onAttach = { [weak screen] in
                calls += 1
                XCTAssertTrue(screen?.secretField("a").isAttached == true)
            }
        }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(try XCTUnwrap(second).isAttached)
        XCTAssertTrue(screen.secretField("b") === second)
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertEqual(calls, 2)
    }

    func testValuesSetBeforeLayoutReachTheRightKindOfField() throws {
        let screen = try make("""
        VStack {
            TextField("Name").id("name")
            TextField("Password").secretField("proxy.password")
        }
        """, size: CGSize(width: 300, height: 100))
        screen.setText("name", "Public")
        screen.setText("proxy.password", "Synthetic")
        XCTAssertEqual(screen.text("name"), "Public")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().map(\.value), ["Public", ""])
        XCTAssertEqual(screen.secretField("proxy.password").text, "Synthetic")
    }

    func testAReusedEditorCannotCarryASecretIntoAnOnChangeField() throws {
        let document = try LoomCompiler.compile("""
        state hidden = true
        state events = []
        VStack {
            TextField("Input").secretField(hidden ? "key" : "")
                .onChange { events = events + [newValue] }
        }
        """)
        let screen = try Screen(document: document, title: "", size: CGSize(width: 300, height: 100), state: [:])
        _ = try hideTypedSecret(screen)
        XCTAssertEqual(screen.runtime.value(of: "events"), .list([]))
    }

    func testSynchronousLayoutRetiresASecretEditorBeforeTheNextFrame() throws {
        let screen = try make("""
        state hidden = true
        VStack { TextField("Input").secretField(hidden ? "key" : "").id("key") }
        """, size: CGSize(width: 300, height: 100))
        let host: any LoomSecretFieldHost = screen
        let field = host.secretField("key")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        let verbose = Log.verbose, record = Log.record
        defer { Log.verbose = verbose; Log.record = record }
        var messages: [String] = []
        Log.verbose = true
        Log.record = { messages.append($0) }
        for update in [host.updateNow, screen.relayout, screen.layOut] {
            XCTAssertTrue(field.focus())
            field.set("Synthetic")
            host.runtime.set("hidden", .bool(false))
            update()
            XCTAssertNil(screen.painter.field)
            XCTAssertFalse(field.isAttached)
            XCTAssertEqual(field.text, "")
            XCTAssertEqual(screen.accessNodes().first?.value, "")
            screen.key("left", modifiers: 0)
            XCTAssertNil(screen.painter.field)
            XCTAssertFalse(messages.contains { $0.contains("Synthetic") })
            host.runtime.set("hidden", .bool(true))
            update()
            XCTAssertTrue(field.isAttached)
            XCTAssertEqual(field.text, "")
        }
    }

    func testResizingACodeFieldTruncatesTheStoredAndFocusedCode() throws {
        let screen = try make("""
        state length = 6
        VStack { CodeField(count: length).secretField("code") }
        """, size: CGSize(width: 300, height: 100))
        let field = screen.secretField("code")
        var submissions: [String] = []
        field.onSubmit = { submissions.append($0) }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(field.focus())
        field.set("123456")
        screen.runtime.set("length", .int(4))
        screen.updateNow()
        XCTAssertEqual(field.text, "1234")
        XCTAssertEqual(screen.painter.field?.edit.text, "1234")
        field.submit()
        screen.frame(screen.initialSize, scale: 1, time: 1)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(submissions, ["1234", "1234"])
        screen.runtime.set("length", .int(6))
        screen.updateNow()
        XCTAssertEqual(screen.painter.field?.edit.limit, 6)
        field.submit()
        XCTAssertEqual(field.text, "1234")
        XCTAssertEqual(submissions, ["1234", "1234"])
    }

    func testLegacyValuesWaitForTheirFieldAndNeverPopulateAPublicNamesake() throws {
        let screen = try make("""
        state ready = false
        VStack {
            TextField("Public").id("key")
            if ready {
                TextField("Password").secretField("key")
                TextField("Name").id("name")
            }
        }
        """, size: CGSize(width: 300, height: 140))
        let field = screen.secretField("key")
        screen.setText("name", "Public name")
        screen.setText("key", "Synthetic")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertFalse(field.isAttached)
        XCTAssertEqual(screen.accessNodes().map(\.value), [""])
        screen.setText("key", "Second")
        XCTAssertEqual(screen.accessNodes().map(\.value), [""])
        screen.runtime.set("ready", .bool(true))
        screen.updateNow()
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(field.text, "Second")
        XCTAssertEqual(screen.accessNodes().map(\.value), ["", "", "Public name"])
    }

    func testAttachmentCanHideItsFieldSynchronouslyWithoutReenteringAttachment() throws {
        let screen = try make("""
        state hidden = true
        VStack { TextField("Input").secretField(hidden ? "key" : "").id("key") }
        """, size: CGSize(width: 300, height: 100))
        let field = screen.secretField("key")
        var attachments = 0
        field.onAttach = { [weak screen, weak field] in
            guard let screen, let field else { return }
            attachments += 1
            field.set("Synthetic")
            screen.runtime.set("hidden", .bool(false))
            screen.updateNow()
            XCTAssertFalse(field.isAttached)
            XCTAssertEqual(field.text, "")
            XCTAssertEqual(screen.accessNodes().first?.value, "")
        }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(attachments, 1)
        XCTAssertFalse(field.isAttached)
    }
}

import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomUI
import XCTest

final class DocumentHostTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 100) }
    private let changingField = """
    state hidden = true
    VStack { TextField("Input").secretField(hidden ? "key" : "").id("key") }
    """

    private var attachments = 0, submissions: [String] = []

    private func track(_ field: LoomSecretField) -> LoomSecretField {
        field.onAttach = { [unowned self] in attachments += 1 }
        field.onSubmit = { [unowned self] in submissions.append($0) }
        return field
    }

    func testAHostUpdatesTheMountedDocumentAndReportsTheCurrentViewport() throws {
        let screen = try open("""
        state title = "Before"
        VStack { Text(title).id("title") }
        """)
        let host: any LoomDocumentHost = screen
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
        """)
        let host: any LoomSecretFieldHost = screen
        let field = track(host.secretField("password"))
        var legacy: [String] = []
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
        let drew = Desktop.drawsFrames, before = LoomView.makeSurface, window = LoomViewWindow(size: size)
        addTeardownBlock { (LoomView.makeSurface, Desktop.drawsFrames) = (before, drew) }
        prepareDesktopText()
        DesktopStage.install()
        Desktop.drawsFrames = true
        let stage = try DesktopStage(window, title: "Fields")
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let draw = {
            for _ in 0 ..< 3 { stage.draw(in: window.root.frame.size) }
        }
        draw()
        return (stage, view, draw)
    }

    func testFocusedSecretCodeDrawsInsideItsHostWithoutAPublicPicture() throws {
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
        let (stage, view, draw) = try staged(#"CodeField(count: 4).secretField("code").frame(width: 204, height: 40)"#)
        let page = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(view.secretField("code").focus())
        for secure in [false, true] {
            view.setAccessibilitySubrole(secure ? .secureTextField : nil)
            draw()
            presentFrame(stage.screen, stage.screen.size)
            XCTAssertEqual(page.isSecret, secure)
            XCTAssertTrue(page.editing && page.drawsRustPage && stage.screen.drawsRustPage)
            XCTAssertNil(page.presentedPicture().image)
            XCTAssertNil(stage.screen.presentedPicture().image)
        }
    }

    func testAFieldTheHostBringsTakesTheInputOfItsName() throws {
        let source = #"VStack { TextField("Password").secure(true).secretField("password").id("entry") }"#
        let (stage, view, draw) = try staged(source)
        defer { withExtendedLifetime(stage) {} }
        let early = LoomSecretField(), late = track(LoomSecretField())
        early.onAttach = { [weak early] in early?.set("saved") }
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
        """)
        let field = track(screen.secretField("code"))
        screen.frame(screen.initialSize, scale: 1, time: 0)
        field.set("1234")
        field.submit()
        XCTAssertEqual(submissions, ["1234"])
        screen.runtime.set("shown", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertFalse(field.focus())
        XCTAssertEqual(field.text, "")
        field.set("9876")
        field.submit()
        XCTAssertEqual(screen.text("code"), "")
        screen.runtime.set("shown", .bool(true))
        screen.frame(screen.initialSize, scale: 1, time: 2)
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(attachments, 2)
        XCTAssertEqual(field.text, "")
        XCTAssertTrue(field.focus())
        screen.type("5678")
        XCTAssertEqual(submissions, ["1234", "5678"])
    }

    func testBindingAfterLayoutDoesNotKeepTheScreenAlive() throws {
        weak var mounted: Screen?
        let field: LoomSecretField
        do {
            let screen = try open(#"VStack { TextField("Password").secretField("password") }"#)
            mounted = screen
            field = screen.secretField("password")
            XCTAssertTrue(field.isAttached)
            field.set("temporary")
            XCTAssertEqual(field.text, "temporary")
        }
        XCTAssertNil(mounted)
        XCTAssertFalse(field.isAttached)
        XCTAssertFalse(field.focus())
        XCTAssertEqual(field.text, "")
    }

    func testSecretAndOrdinaryFieldsWithTheSameNameStaySeparateInEitherOrder() throws {
        let secret = #"TextField("Password").secure(true).secretField("password").id("entry")"#
        let ordinary = #"TextField("Nonsecret").id("password")"#
        for fields in [[secret, ordinary], [ordinary, secret]] {
            let screen = try make("VStack {\n" + fields.joined(separator: "\n") + "\n}")
            submissions.removeAll()
            let field = track(screen.secretField("password"))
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
        let screen = try make(#"VStack { CodeField(count: 4).secretField("code") }"#)
        let field = track(screen.secretField("code"))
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
        let screen = try make(changingField)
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
        """)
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
        """)
        screen.setText("name", "Public")
        screen.setText("proxy.password", "Synthetic")
        XCTAssertEqual(screen.text("name"), "Public")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().map(\.value), ["Public", ""])
        XCTAssertEqual(screen.secretField("proxy.password").text, "Synthetic")
    }

    func testAReusedEditorCannotCarryASecretIntoAnOnChangeField() throws {
        let screen = try make("""
        state hidden = true
        state events = []
        VStack {
            TextField("Input").secretField(hidden ? "key" : "")
                .onChange { events = events + [newValue] }
        }
        """)
        _ = try hideTypedSecret(screen)
        XCTAssertEqual(screen.runtime.value(of: "events"), .list([]))
    }

    func testSynchronousLayoutRetiresASecretEditorBeforeTheNextFrame() throws {
        let screen = try make(changingField)
        let field = screen.secretField("key")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        var messages: [String] = []
        hold(Log.verbose, true) { Log.verbose = $0 }
        hold(Log.record, { messages.append($0) }) { Log.record = $0 }
        for update in [screen.updateNow, screen.relayout, screen.layOut] {
            XCTAssertTrue(field.focus())
            field.set("Synthetic")
            screen.runtime.set("hidden", .bool(false))
            update()
            XCTAssertNil(screen.painter.field)
            XCTAssertFalse(field.isAttached)
            XCTAssertEqual(field.text, "")
            XCTAssertEqual(screen.accessNodes().first?.value, "")
            screen.key("left", modifiers: 0)
            XCTAssertNil(screen.painter.field)
            XCTAssertFalse(messages.contains { $0.contains("Synthetic") })
            screen.runtime.set("hidden", .bool(true))
            update()
            XCTAssertTrue(field.isAttached)
            XCTAssertEqual(field.text, "")
        }
    }

    func testResizingACodeFieldTruncatesTheStoredAndFocusedCode() throws {
        let screen = try make("""
        state length = 6
        VStack { CodeField(count: length).secretField("code") }
        """)
        let field = track(screen.secretField("code"))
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
        let screen = try make(changingField)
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

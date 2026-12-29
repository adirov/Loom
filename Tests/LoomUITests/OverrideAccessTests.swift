import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

func tempDir() -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("loom-override-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

final class OverrideAccessTests: XCTestCase {
    let key = Data((0..<32).map { UInt8($0 &* 7 &+ 3) })
    var bases: [String: String] = [:]
    var served: [String: String] = [:]
    var build = "100"

    let base = """
    import host
    state query = ""
    VStack {
        Text("Artist")
            .onTap { host.search(query) }
        Text("Track")
    }
    """

    override func setUp() {
        super.setUp()
        LoomCompilation.useInProcessCompiler()
        bases = ["player": base, "locked.screen": base]
        build = "100"
        refreshVersioning()
    }

    override func tearDown() {
        LoomScreenResolver.versioning = nil
        LoomScreenResolver.lockedScreen = nil
        super.tearDown()
    }

    func refreshVersioning() {
        LoomScreenResolver.versioning = LoomOverrideVersioning(flavour: "beta", build: build, abi: String(repeating: "b", count: 64), revision: { 0 }, screen: { [unowned self] in self.served[$0] ?? "" })
    }

    static func libraries() -> LoomLibraries {
        let libraries = LoomLibraries([
            LoomLibrary(name: "host", summary: "Test host", functions: [
                LoomFunction("search", ["query"], kind: .action, access: .app, summary: "Searches for the query."),
                LoomFunction("share", ["text"], kind: .action, access: .app, summary: "Shares the text."),
                LoomFunction("logout", kind: .action, access: .app, sensitive: .signIn, summary: "Signs out."),
            ]),
            LoomLibrary(name: "pay", summary: "Payments", sensitive: .money, functions: [
                LoomFunction("send", ["amount"], kind: .action, access: .app, summary: "Sends Stars."),
            ]),
        ])
        for name in ["host.search", "host.share", "host.logout", "pay.send"] {
            libraries.implementAction(name) { _, _ in }
        }
        return libraries
    }

    func resolver(_ dir: URL, grants: Bool = true) -> LoomScreenResolver {
        var resolver = LoomScreenResolver(directory: dir, prelude: nil, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        resolver.libraries = OverrideAccessTests.libraries()
        resolver.grantsAppAccess = grants
        return resolver
    }

    func bundled(_ id: String = "player") throws -> Document {
        try LoomCompiler.compile(bases[id] ?? base, libraries: OverrideAccessTests.libraries(), trust: .app)
    }

    func origin(_ resolver: LoomScreenResolver, _ id: String = "player") throws -> LoomScreenOrigin {
        resolver.resolve(id: id, bundled: try bundled(id)).1
    }

    func withSnow(_ source: String) -> String {
        source.replacingOccurrences(of: "Text(\"Track\")", with: "Text(\"Track\")\n    Text(\"snow\")")
    }

    func testAnOverrideOfAScreenThatUsesAnAppFunctionCompiles() throws {
        let dir = tempDir()
        let resolver = resolver(dir)
        XCTAssertEqual(resolver.documentTrust, .app)
        XCTAssertNil(resolver.validate(id: "player", source: withSnow(base), bundled: try bundled()))
        try resolver.writeOverride(id: "player", source: withSnow(base), request: "falling snow", baseSource: base)
        guard case .override = try origin(resolver) else { return XCTFail("\(try origin(resolver))") }

        let user = self.resolver(dir, grants: false)
        guard case let .rejectedOverride(_, reason) = try origin(user) else { return XCTFail() }
        XCTAssertTrue(reason.contains("host.search needs app access"), reason)
    }

    func testAnyNonSensitiveAppFunctionCompiles() throws {
        let resolver = resolver(tempDir())
        let added = withSnow(base).replacingOccurrences(of: "Text(\"snow\")", with: "Text(\"snow\").onTap { host.share(\"hi\") }")
        XCTAssertNil(resolver.validate(id: "player", source: added, bundled: try bundled()))
    }

    func testSensitiveFunctionsAreRefusedWithTheReason() throws {
        let resolver = resolver(tempDir())
        let logout = base.replacingOccurrences(of: "Text(\"Track\")", with: "Text(\"Track\").onTap { host.logout() }")
        let problem = try XCTUnwrap(resolver.validate(id: "player", source: logout, bundled: try bundled()))
        XCTAssertTrue(problem.contains("host.logout signs in or out, so a screen change can't use it"), problem)

        let pay = "import pay\n" + base.replacingOccurrences(of: "Text(\"Track\")", with: "Text(\"Track\").onTap { pay.send(5) }")
        let refused = try XCTUnwrap(resolver.validate(id: "player", source: pay, bundled: try bundled()))
        XCTAssertTrue(refused.contains("pay.send moves money"), refused)

        XCTAssertThrowsError(try LoomCompiler.compile(logout, libraries: OverrideAccessTests.libraries().refusingSensitive(), trust: .app)) { error in
            let failure = error as? CompileError
            XCTAssertEqual(failure?.line, 6)
            XCTAssertTrue(failure?.message.contains("host.logout signs in or out") == true, "\(error)")
        }
        XCTAssertNoThrow(try LoomCompiler.compile(logout, libraries: OverrideAccessTests.libraries(), trust: .app), "bundled screens keep their sensitive functions")

        let unchecked = try LoomCompiler.compile(logout, libraries: OverrideAccessTests.libraries(), trust: .app)
        XCTAssertNotNil(OverrideAccessTests.libraries().refusingSensitive().violation(unchecked, trust: .app), "a document compiled elsewhere is still refused")
        XCTAssertNil(OverrideAccessTests.libraries().violation(unchecked, trust: .app))

        let dir = tempDir()
        let writer = self.resolver(dir)
        try writer.writeOverride(id: "player", source: logout, request: "sign out", baseSource: base)
        guard case let .rejectedOverride(_, reason) = try origin(writer) else { return XCTFail() }
        XCTAssertTrue(reason.contains("host.logout"), reason)
    }

    func testSensitiveFlagsSurviveRenamingAndMerging() {
        let libraries = OverrideAccessTests.libraries()
        XCTAssertEqual(libraries.function("pay.send")?.sensitive, .money)
        XCTAssertEqual(libraries.function("host.logout")?.sensitive, .signIn)
        XCTAssertNil(libraries.function("host.search")?.sensitive)
        XCTAssertEqual(libraries.sensitiveFunctions.map { $0.name }, ["host.logout", "pay.send"])
        let merged = LoomLibraries.standard.merged(with: libraries.refusingSensitive())
        XCTAssertTrue(merged.refusesSensitive)
        XCTAssertEqual(merged.function("pay.send")?.sensitive, .money)
        XCTAssertFalse(LoomLibraries.standard.merged(with: libraries).refusesSensitive)
    }

    func testRuntimeDoesNotBindSensitiveFunctionsForRefusingLibraries() throws {
        let libraries = OverrideAccessTests.libraries()
        var calls: [String] = []
        libraries.implementAction("host.logout") { _, _ in calls.append("logout") }
        libraries.implementAction("host.search") { _, _ in calls.append("search") }
        let document = try LoomCompiler.compile("""
        import host
        state n = 0
        on go() { host.search("a"); host.logout() }
        Text("x")
        """, libraries: libraries, trust: .app)
        let refused = LoomTestPage(document: document, libraries: libraries.refusingSensitive(), trust: .app)
        XCTAssertTrue(refused.handle("go"))
        XCTAssertEqual(calls, ["search"])
        let bundled = LoomTestPage(document: document, libraries: libraries, trust: .app)
        XCTAssertTrue(bundled.handle("go"))
        XCTAssertEqual(calls, ["search", "search", "logout"])
    }

    func testLockedAndSensitiveScreensAreRefused() throws {
        LoomScreenResolver.lockedScreen = { $0.hasPrefix("locked.") }
        let resolver = resolver(tempDir())
        XCTAssertThrowsError(try resolver.writeOverride(id: "locked.screen", source: withSnow(base), baseSource: base))
        XCTAssertEqual(resolver.validate(id: "locked.screen", source: withSnow(base), bundled: try bundled("locked.screen")), "locked.screen is a locked screen and can't be changed")
        let sensitive = try LoomCompiler.compile("meta sensitive = true\n" + base, libraries: OverrideAccessTests.libraries(), trust: .app)
        XCTAssertEqual(resolver.changeRefusal(id: "player", bundled: sensitive), "player is a sensitive screen and can't be changed")
    }

    func testMergeUsesTheSameRules() throws {
        let dir = tempDir()
        let resolver = resolver(dir)
        let reconciler = LoomOverrideReconciler(resolver: resolver, baseSource: { [unowned self] in self.bases[$0] }, bundledDocument: { [unowned self] id in
            try? self.bundled(id)
        })
        let mine = withSnow(base).replacingOccurrences(of: "Text(\"snow\")", with: "Text(\"snow\").onTap { host.share(\"snow\") }")
        try resolver.writeOverride(id: "player", source: mine, request: "falling snow", baseSource: base)
        bases["player"] = base.replacingOccurrences(of: "Text(\"Artist\")", with: "Text(\"Performer\")")
        build = "101"
        refreshVersioning()
        XCTAssertEqual(reconciler.reconcile(id: "player"), .reapplied)
        let merged = try XCTUnwrap(reconciler.previousSource(id: "player"))
        XCTAssertTrue(merged.contains("Performer") && merged.contains("host.share"), merged)

        let sneaky = merged.replacingOccurrences(of: "host.share(\"snow\")", with: "host.logout()")
        try resolver.writeOverride(id: "player", source: sneaky, request: "falling snow", baseSource: bases["player"])
        bases["player"] = bases["player"]!.replacingOccurrences(of: "Text(\"Performer\")", with: "Text(\"Singer\")")
        build = "102"
        refreshVersioning()
        guard case let .pending(reason) = reconciler.reconcile(id: "player") else { return XCTFail() }
        XCTAssertTrue(reason.contains("host.logout signs in or out"), reason)
    }

    func host(_ dir: URL, screens: URL) throws -> LoomDirectoryHost {
        let url = screens.appendingPathComponent("player.loom")
        try base.write(to: url, atomically: true, encoding: .utf8)
        let libraries = OverrideAccessTests.libraries()
        return LoomDirectoryHost(bundled: { ["player": url] }, overrides: dir, renderDirectory: tempDir(), prelude: nil,
                                 context: {
                                     var context = LoomUIContext(theme: .light, localize: { $0 })
                                     context.libraries = libraries
                                     return context
                                 }, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true, grantsAppAccess: true)
    }

    func testEditScreenAppliesExactEditsAndKeepsTheRecord() throws {
        let dir = tempDir()
        let host = try host(dir, screens: tempDir())
        let tools = LoomAgentTools(host: host)
        let edits: [[String: Any]] = [["old": "    Text(\"Track\")\n", "new": "    Text(\"Track\")\n    Text(\"snow\")\n"]]

        let dry = tools.call("loom_edit_screen", ["id": "player", "edits": edits, "dry_run": true])
        XCTAssertEqual(dry["installed"] as? Bool, false, "\(dry)")
        XCTAssertTrue((dry["diff"] as? String)?.contains("+    Text(\"snow\")") == true, "\(dry)")
        XCTAssertNil(dry["errors"])
        XCTAssertEqual(tools.call("loom_read_screen", ["id": "player"])["source"] as? String, base)

        let checked = tools.call("loom_check", ["id": "player", "edits": edits])
        XCTAssertNil(checked["errors"], "\(checked)")
        XCTAssertNotNil(checked["diff"])

        let written = tools.call("loom_edit_screen", ["id": "player", "edits": edits, "request": "falling snow"])
        XCTAssertEqual(written["version"] as? Int, 1, "\(written)")
        XCTAssertTrue((written["diff"] as? String)?.contains("+    Text(\"snow\")") == true)
        let current = try XCTUnwrap(tools.call("loom_read_screen", ["id": "player"])["source"] as? String)
        XCTAssertTrue(current.contains("Text(\"snow\")"))

        let second = tools.call("loom_edit_screen", ["id": "player", "edits": [["old": "Text(\"snow\")", "new": "Text(\"more snow\")"]], "request": "more snow"])
        XCTAssertEqual(second["version"] as? Int, 2, "\(second)")
        let record = try XCTUnwrap(host.resolver.record(id: "player"))
        XCTAssertEqual(record.request, "falling snow\nmore snow")
        XCTAssertTrue(record.diff.contains("-    Text(\"Track\")") == false && record.diff.contains("+    Text(\"more snow\")"), record.diff)
        XCTAssertEqual(record.baseSource, LoomOverrideRecord.sha256(base))
    }

    func testEditScreenRefusesAmbiguousMissingAndSensitiveEdits() throws {
        let tools = LoomAgentTools(host: try host(tempDir(), screens: tempDir()))
        let missing = tools.call("loom_edit_screen", ["id": "player", "edits": [["old": "Text(\"Nope\")", "new": "x"]]])
        XCTAssertEqual(missing["ok"] as? Bool, false)
        XCTAssertTrue((missing["error"] as? String)?.contains("edit 1: old text is not in the screen") == true, "\(missing)")

        let twice = tools.call("loom_edit_screen", ["id": "player", "edits": [["old": "Text(\"Track\")", "new": "Text(\"T\")"], ["old": "Text(", "new": "Label("]]])
        XCTAssertTrue((twice["error"] as? String)?.contains("edit 2: old text occurs more than once") == true, "\(twice)")
        XCTAssertEqual(tools.call("loom_read_screen", ["id": "player"])["source"] as? String, base, "edits apply all or nothing")

        let broken = tools.call("loom_edit_screen", ["id": "player", "edits": [["old": "Text(\"Track\")", "new": "Text(\"Track\""]]])
        XCTAssertEqual(broken["installed"] as? Bool, false)
        let error = try XCTUnwrap((broken["errors"] as? [[String: Any]])?.first)
        XCTAssertGreaterThan(error["line"] as? Int ?? 0, 0)

        let sensitive = tools.call("loom_edit_screen", ["id": "player", "edits": [["old": "host.search(query)", "new": "host.logout()"]]])
        XCTAssertEqual(sensitive["installed"] as? Bool, false)
        let refusal = try XCTUnwrap((sensitive["errors"] as? [[String: Any]])?.first)
        XCTAssertTrue((refusal["message"] as? String)?.contains("host.logout signs in or out, so a screen change can't use it") == true, "\(refusal)")
        XCTAssertEqual(refusal["line"] as? Int, 5)
    }

    func testEditsApplyInOrderAndExactlyOnce() throws {
        XCTAssertEqual(try LoomAgentTools.apply([["old": "a", "new": "b"], ["old": "bc", "new": "x"]], to: "ac"), "x")
        XCTAssertThrowsError(try LoomAgentTools.apply([["old": "aa", "new": "b"]], to: "aaa"))
        XCTAssertThrowsError(try LoomAgentTools.apply([["old": "a", "new": "a"]], to: "a"))
    }

    func navigateLibraries(onLink: @escaping () -> Void) -> LoomLibraries {
        let navigate = LoomLibraries([
            LoomLibrary(name: "navigate", summary: "Navigation", functions: [
                LoomFunction("link", ["url"], kind: .action, access: .user, summary: "Opens the link."),
            ]),
        ])
        navigate.implementAction("navigate.link") { _, _ in onLink() }
        return LoomLibraries.standard.merged(with: navigate)
    }

    func testRenderRecordsAppActionsInsteadOfRunningThem() throws {
        var linked = false
        let libraries = navigateLibraries { linked = true }
        let host = LoomDirectoryHost(bundled: { [:] }, overrides: tempDir(), renderDirectory: tempDir(), prelude: nil,
                                     context: {
                                         var context = LoomUIContext(theme: .light, localize: { $0 })
                                         context.libraries = libraries
                                         return context
                                     }, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        let tools = LoomAgentTools(host: host)
        let source = """
        import navigate
        import events
        state opened = 0
        VStack {
            Button("Open") { navigate.link("file:///Applications/Test.app"); navigate.link("file:///Applications/Test.app"); events.send("tapped", 1); emit("tapped"); opened = 1 }.id("go")
        }
        """
        let result = tools.call("loom_render", ["source": source, "actions": [["tap": "go"]]])
        XCTAssertNil(result["errors"], "\(result)")
        XCTAssertFalse(linked, "the preview must not run the app action")
        XCTAssertEqual(result["skippedActions"] as? [String], ["navigate.link"], "\(result)")
        XCTAssertEqual((result["state"] as? [String: Any])?["opened"] as? Int, 1, "the tap still runs the handler: \(result)")
        let notes = try XCTUnwrap(result["notes"] as? [String], "\(result)")
        XCTAssertTrue(notes.contains { $0.contains("previews don't run app actions; skipped: navigate.link") }, "\(notes)")
        let events = (result["events"] as? [[String: Any]]) ?? []
        XCTAssertEqual(events.compactMap { $0["event"] as? String }, ["tapped"], "standard actions keep working: \(result)")
    }

    func testRecordingActionsKeepsWhatTheKeptLibrariesImplement() throws {
        var ran: [String] = []
        let declarations = [
            LoomLibrary(name: "a", summary: "Test", functions: [
                LoomFunction("keep", kind: .action, access: .user, summary: "Kept."),
                LoomFunction("drop", kind: .action, access: .user, summary: "Replaced."),
            ]),
        ]
        let all = LoomLibraries(declarations)
        all.implementAction("a.keep") { _, _ in ran.append("keep") }
        all.implementAction("a.drop") { _, _ in ran.append("drop") }
        let kept = LoomLibraries(declarations)
        kept.implementAction("a.keep") { _, _ in }
        var recorded: [String] = []
        let recording = all.recordingActions(keeping: kept) { recorded.append($0) }
        let document = try LoomCompiler.compile("import a\nButton(\"x\") { a.keep(); a.drop() }", libraries: recording, trust: .user)
        let resolved = recording.resolve(document, trust: .user)
        let call = LoomCall { _, _ in }
        for name in ["a.keep", "a.drop"] {
            let index = try XCTUnwrap(document.functions.firstIndex(of: name))
            try XCTUnwrap(resolved.actions[index])([], call)
        }
        XCTAssertEqual(ran, ["keep"])
        XCTAssertEqual(recorded, ["a.drop"])
    }
}

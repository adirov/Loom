import CLoomHost
import Foundation
import PlatformServices
import XCTest
@testable import LinuxPortal

final class WebViewTests: XCTestCase {
    private static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("loom-web-\(UUID().uuidString)").path
    private static let pages = [
        "one": "<title>One</title><body style='margin:0'><a id=link href=two style='position:absolute;left:0;top:0;width:100px;height:50px'>a</a><script>webkit.messageHandlers.app.postMessage({event: 'ready', raw: typeof window.chrome, count: 1})</script>",
        "two": "<title>Two</title><body style='margin:0'><input id=field oninput='webkit.messageHandlers.app.postMessage({typed: value})' style='position:absolute;left:0;top:0;width:150px;height:40px'>two words",
        "fields": "<title>Fields</title><input id=first><input id=second>",
        "form": "<title>Form</title><body style='margin:0'><input id=field oninput='webkit.messageHandlers.app.postMessage({typed: value})' style='position:absolute;left:0;top:0;width:150px;height:40px'>",
        "frame": "<title>Frame</title><iframe src=one></iframe>",
        "box": "<title>Box</title><script>webkit.messageHandlers.app.postMessage({event: 'boxed'})</script>",
        "ask": "<title>Ask</title><script>webkit.messageHandlers.app.postMessage({event: String(confirm('Sure?')) + typeof prompt('Name')})</script>",
        "paste": "<title>Paste</title><body onclick='navigator.clipboard.readText().then(() => \"read\", error => error.name).then(typed => webkit.messageHandlers.app.postMessage({typed}))'><input id=first><p style='height:100px'>",
        "keys": "<title>Keys</title><body style='height: 3000px'><input id=first><script>let kept = 0, keys = []; for (const kind of ['keydown', 'wheel']) addEventListener(kind, e => { keys.push((e.ctrlKey ? 'Ctrl+' : '') + (e.keyCode || kind)); if (e.keyCode == kept) e.preventDefault() })</script>",
        "framed": "<title>Framed</title><iframe src=keys></iframe>",
        "nested": "<title>Nested</title><iframe src=framed></iframe>",
    ]

    override class func tearDown() {
        super.tearDown()
        try? FileManager.default.removeItem(atPath: folder)
    }

    private final class Browser {
        var view: PlatformWebView!
        private(set) weak var page: HostWebPage?
        var log: [String] = [], messages: [PlatformWebMessage] = []
        var allows: (URL?) -> Bool? = { _ in true }
        var held: [PlatformReply<Bool>] = [], tokens: [PlatformWebLoad?] = []

        init(store: PlatformWebStore = .ephemeral, _ change: (PlatformWebViewSetup) -> Void = { _ in }) throws {
            let setup = PlatformWebViewSetup(messageName: "app", store: store)
            setup.loaders = ["site": { url, reply in
                let name = url.lastPathComponent, page = WebViewTests.pages[name]
                var headers = ["Content-Type": "text/html"]
                if name == "box" { headers["Content-Security-Policy"] = "sandbox allow-scripts" }
                reply(.success(PlatformWebResponse(status: page == nil ? 404 : 200, headers: headers, body: Data((page ?? "none").utf8))))
                return nil
            }]
            change(setup)
            let views = HostWebViews(helper: try WebViewTests.helper(), folder: WebViewTests.folder)
            view = views.views.makeView(setup) { [weak self] in self?.receive($0) }
            page = HostWebEngine.shared.latest
        }

        deinit { view?.close() }

        private func receive(_ event: PlatformWebEvent) {
            switch event {
            case let .decide(request, reply): log.append("decide \(request.url?.lastPathComponent ?? "")\(request.isLink ? " link" : "")")
                if let answer = allows(request.url) { reply(answer) } else { held.append(reply) }
            case .started: log.append("started")
            case let .committed(load): log.append("committed"); tokens.append(load)
            case .finished: log.append("finished")
            case let .failed(error, isCommitted): log.append("failed \(error) \(isCommitted)")
            case let .address(url): log.append("address \(url.lastPathComponent)\(url.fragment.map { "#" + $0 } ?? "")")
            case let .title(title): if !title.isEmpty { log.append("title \(title)") }
            case let .message(message): messages.append(message)
            case let .newWindow(url): log.append("window \(url.lastPathComponent)")
            case let .confirm(text, reply): log.append("confirm \(text)"); reply(true)
            default: break
            }
        }

        @discardableResult
        func load(_ page: String, from site: String = "site://pages") -> PlatformWebLoad? { view.load(PlatformWebRequest(URL(string: "\(site)/\(page)")!)) }

        func wait(_ what: String = "finished", file: StaticString = #filePath, line: UInt = #line) {
            wait(file: file, line: line) { self.log.contains(what) }
        }

        func wait(file: StaticString = #filePath, line: UInt = #line, _ holds: () -> Bool) {
            let end = Date(timeIntervalSinceNow: 20)
            while !holds(), Date() < end { WebViewTests.turn() }
            XCTAssertTrue(holds(), "\(log) \(messages)", file: file, line: line)
        }

        func ask(_ function: String, isolated: Bool = false) -> Any? {
            var answer: Result<Any?, PlatformWebScriptError>?
            view.call(function, arguments: [:], isolated: isolated) { answer = $0 }
            wait { answer != nil }
            return (try? answer?.get()) ?? nil
        }

        func take() -> [String] { defer { log = [] }; return log.filter { !$0.hasPrefix("title") } }

        func click(_ x: Double, _ y: Double, button: UInt32 = 0) {
            for kind: UInt32 in 0...2 { page?.mouse(kind, at: CGPoint(x: x, y: y), button: button, clicks: 1, modifiers: 0) }
        }
    }

    private final class Pane: HostWebPane {
        weak var page: HostWebPage?
        var log: [String] = []
        var takesKey: (String) -> Bool = { _ in false }
        var frame = CGRect.zero, isHidden = false, alphaValue: CGFloat = 1
        var bounds: CGRect { frame }
        var exposedBounds: CGRect { frame }
        let isConcealed = false, isFlipped = true, hostWindow: PlatformWindow? = nil, parentHost: PlatformHost? = nil, subhosts: [PlatformHost] = []
        func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool { log.append("\(name) \(modifiers)"); return takesKey(name) }
        let pasteTitle = "Insert"
        var isDark = false
        var choice: Int?
        func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void) {
            log.append("\(options.map { $0.command ?? $0.title }) \(area == nil)")
            chosen(choice)
        }
        func withdrawOptions() {}
        func isWithin(_ ancestor: PlatformHost) -> Bool { false }
        func point(_ point: CGPoint, toHost target: PlatformHost?) -> CGPoint { point }
        func point(_ point: CGPoint, fromHost source: PlatformHost?) -> CGPoint { point }
        func rect(_ rect: CGRect, toHost target: PlatformHost?) -> CGRect { rect }
        func rect(_ rect: CGRect, fromHost source: PlatformHost?) -> CGRect { rect }
        func attachSlot(_ slot: PlatformHost, below sibling: PlatformHost?) {}
        func removeFromSuperview() {}
        func deliver(_ event: PlatformInputEvent) {}
        func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    private struct Typing {
        let pane: Pane
        let browser: Browser

        func heard() -> String { browser.ask("return keys.splice(0).join(' ')") as? String ?? "" }

        func press(_ keys: String..., flags: UInt32 = 0) {
            for key in keys {
                for down: UInt32 in [16, 0] { browser.page?.key(key, text: flags == 0 && key.count == 1 ? key : "", flags: flags | down) }
            }
            WebViewTests.turn(for: 0.5)
        }
    }

    private func typing(in name: String = "keys", _ body: (Typing) throws -> Void) throws {
        let pane = Pane()
        HostWebViews.makePane = { pane }
        defer { HostWebViews.makePane = { nil } }
        let browser = try browser(showing: name, width: 400, height: 300)
        browser.page?.focus(step: 1)
        browser.wait { browser.ask("let page = document; while (page.activeElement.contentDocument) page = page.activeElement.contentDocument; return page.activeElement.id") as? String == "first" }
        _ = browser.ask("if (typeof keys === 'object') keys.length = 0")
        try body(Typing(pane: pane, browser: browser))
    }

    func testAPageReadsTheClipboardOnlyAfterAChoiceInTheMenu() throws {
        try typing(in: "paste") { typing in
            for (choice, answer) in [(nil, "NotAllowedError"), (0, "read"), (nil, "NotAllowedError")] {
                (typing.pane.choice, typing.pane.log, typing.browser.messages) = (choice, [], [])
                typing.browser.click(30, 40)
                typing.browser.wait { !typing.browser.messages.isEmpty }
                XCTAssertEqual(typing.browser.messages.last?.fields["typed"], answer)
                XCTAssertEqual(typing.pane.log, ["[\"Insert\"] true"])
            }
        }
    }

    func testEscapeAsksTheAppBeforeThePage() throws {
        try typing { typing in
            typing.press("escape")
            XCTAssertEqual(typing.pane.log, ["escape 0"])
            XCTAssertEqual(typing.heard(), "27")
            typing.pane.takesKey = { $0 == "escape" }
            typing.press("escape")
            typing.press("escape", flags: 32)
            XCTAssertEqual(typing.pane.log, ["escape 0", "escape 0", "escape 32"])
            XCTAssertEqual(typing.heard(), "")
            typing.browser.page?.compose("´")
            typing.press("escape")
            XCTAssertEqual(typing.pane.log.count, 3)
            typing.browser.page?.compose("")
            typing.pane.takesKey = { _ in typing.browser.view.close(); return true }
            typing.press("escape")
            XCTAssertEqual(typing.pane.log.count, 4)
            XCTAssertNil(HostWebEngine.shared.latest)
        }
    }

    func testARightClickInAFieldOffersTheCommandsAndPastesTheTextOfTheApp() throws {
        Platform.current.pasteboard.clearContents()
        Platform.current.pasteboard.setString("from the app", forType: .string)
        try typing(in: "fields") { typing in
            for (choice, text) in [(nil, ""), (2, "from the app")] as [(Int?, String)] {
                (typing.pane.choice, typing.pane.log) = (choice, [])
                typing.browser.click(30, 18, button: 1)
                typing.browser.wait { !typing.pane.log.isEmpty }
                XCTAssertEqual(typing.pane.log, ["[\"cut\", \"copy\", \"paste\", \"selectAll\"] true"])
                typing.browser.wait { typing.browser.ask("return first.value") as? String == text }
            }
        }
    }

    func testEscapeLeavesTheFullScreenOfThePageFirst() throws {
        try typing { typing in
            typing.browser.view.run("document.body.requestFullscreen()", completion: nil)
            typing.browser.wait { typing.browser.ask("return document.fullscreenElement != null") as? Bool == true }
            typing.pane.takesKey = { _ in true }
            typing.press("escape")
            XCTAssertEqual(typing.pane.log, [])
            typing.browser.wait { typing.browser.ask("return document.fullscreenElement == null") as? Bool == true }
            typing.press("escape")
            XCTAssertEqual(typing.pane.log, ["escape 0"])
        }
    }

    func testAShortcutGoesToTheAppUnlessThePageKeepsIt() throws {
        try typing { typing in
            typing.press("f", flags: 2)
            typing.press("g", flags: 2 | 1 | 32)
            XCTAssertEqual(typing.pane.log, ["f 18", "g 51"])
            XCTAssertEqual(typing.heard(), "Ctrl+70 Ctrl+71")
            _ = typing.browser.ask("kept = 70")
            typing.press("f", flags: 2)
            XCTAssertEqual(typing.pane.log.count, 2)
            XCTAssertEqual(typing.heard(), "Ctrl+70")
        }
    }

    func testAPageIsDarkWhenTheAppIsDark() throws {
        try typing { typing in
            typing.pane.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
            for isDark in [true, false, true] {
                typing.pane.isDark = isDark
                typing.browser.page?.show(in: 0, area: typing.pane.bounds, clip: typing.pane.bounds)
                typing.browser.wait { typing.browser.ask("return matchMedia('(prefers-color-scheme: dark)').matches") as? Bool == isDark }
            }
        }
    }

    func testTheKeysOfAPageInAFrameReachTheAppToo() throws {
        for name in ["framed", "nested"] {
            try typing(in: name) { typing in
                typing.press("escape")
                typing.press("f", flags: 2)
                XCTAssertEqual(typing.pane.log, ["escape 0", "f 18"], name)
            }
        }
    }

    func testThePageKeepsTypingEditingAndMovingKeys() throws {
        try typing { typing in
            typing.pane.takesKey = { _ in true }
            typing.press("a", "b", "i", "u", "y", "z", flags: 2)
            typing.press("q", flags: 2 | 4)
            typing.press("f", "left", "enter", "delete")
            XCTAssertEqual(typing.pane.log, [])
            XCTAssertEqual(typing.heard(), "Ctrl+65 Ctrl+66 Ctrl+73 Ctrl+85 Ctrl+89 Ctrl+90 Ctrl+81 70 37 13 46")
        }
    }

    func testCtrlAndTheWheelLeaveTheSizeOfThePage() throws {
        try typing { typing in
            let size = typing.browser.ask("return [devicePixelRatio, innerWidth].join()") as? String
            for _ in 0 ..< 3 { XCTAssertEqual(typing.browser.page?.scroll(at: CGPoint(x: 100, y: 100), dx: 0, dy: 120, modifiers: 18), true) }
            WebViewTests.turn(for: 0.5)
            XCTAssertTrue(typing.heard().contains("Ctrl+wheel"))
            XCTAssertEqual(typing.browser.ask("return [devicePixelRatio, innerWidth].join()") as? String, size)
        }
    }

    func testAPageThatDoesntScrollLeavesTheWheelToItsDocument() throws {
        let browser = try Browser { $0.scrollsVertically = false }
        XCTAssertEqual([(0.0, 40.0), (0, -4), (40, 40)].map { browser.page?.scroll(at: .zero, dx: $0, dy: $1, modifiers: 0) }, [false, false, true])
    }

    private static func turn(for seconds: Double = 0.005) {
        let end = Date(timeIntervalSinceNow: seconds)
        repeat {
            _ = RunLoop.main.run(mode: .default, before: .distantPast)
            Thread.sleep(forTimeInterval: 0.005)
        } while Date() < end
    }

    private static func helper() throws -> String { try XCTUnwrap(ProcessInfo.processInfo.environment["LOOM_WEBKIT"]) }

    override func setUpWithError() throws {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipUnless(environment["LOOM_WEBKIT"] != nil && (environment["DISPLAY"] ?? environment["WAYLAND_DISPLAY"]) != nil, "needs loom-webkit and a display")
        HostMainQueue.wake = {}
    }

    func testAPageLoadsInTheOrderOfTheContractAndSendsAMessage() throws {
        let browser = try Browser()
        browser.load("one")
        browser.wait()
        XCTAssertEqual(browser.take(), ["address one", "decide one", "started", "committed", "finished"])
        XCTAssertEqual(browser.messages, [PlatformWebMessage(body: ["event": "ready", "raw": "undefined"], isMainFrame: true, origin: PlatformWebOrigin(scheme: "site", host: "pages", port: nil))])
        XCTAssertEqual(browser.ask("return 2 + 3") as? Int, 5)
        XCTAssertEqual(browser.ask("return typeof (window.webkit || {}).messageHandlers?.app", isolated: true) as? String, "undefined")
        browser.view.reload()
        browser.wait()
        XCTAssertEqual(browser.take(), ["decide one", "started", "committed", "finished"])
    }

    func testAClickedLinkAFragmentAndTheHistory() throws {
        let browser = try browser(showing: "one", width: 200, height: 100)
        browser.click(20, 20)
        browser.wait()
        XCTAssertEqual(browser.take(), ["decide two link", "address two", "started", "committed", "finished"])
        browser.view.run("location.hash = 'part'", completion: nil)
        browser.wait("address two#part")
        XCTAssertEqual(browser.take().last, "address two#part")
        XCTAssertEqual(browser.view.history.back.count, 2)
        browser.view.go(to: browser.view.history.back[0])
        browser.wait()
        XCTAssertEqual(browser.view.url?.lastPathComponent, "one")
        XCTAssertEqual(browser.view.history.forward.count, 2)
    }

    func testARefusedLinkStaysOnThePage() throws {
        let browser = try browser(showing: "one")
        browser.allows = { _ in false }
        browser.view.run("document.getElementById('link').click()", completion: nil)
        browser.wait("decide two link")
        XCTAssertEqual(browser.ask("return document.title") as? String, "One")
        XCTAssertEqual(browser.take(), ["decide two link"])
        browser.load("two")
        browser.wait("decide two")
        _ = browser.ask("return 1")
        XCTAssertEqual(browser.take(), ["address two", "decide two", "address one"])
    }

    func testTypedAndPastedTextReachThePage() throws {
        let browser = try browser(showing: "two", width: 200, height: 100)
        browser.page?.focus()
        browser.click(20, 20)
        _ = browser.ask("while (document.activeElement.id !== 'field') await new Promise(requestAnimationFrame)")
        for down: UInt32 in [16, 0] { browser.page?.key("ж", text: "ж", flags: down) }
        browser.wait { browser.messages.last?.fields["typed"] == "ж" }
        browser.page?.send("insert", ["text": "жук"])
        browser.wait { browser.messages.last?.fields["typed"] == "жжук" }
        browser.click(20, 20)
        browser.page?.mouse(0, at: CGPoint(x: 30, y: 20), button: 0, clicks: 0, modifiers: 0)
        browser.wait { browser.page?.cursor == 2 }
    }

    func testTabEntersThePageAtItsFirstOrLastField() throws {
        for (step, field): (Int32, String) in [(1, "first"), (-1, "second")] {
            let browser = try browser(showing: "fields", width: 400, height: 100)
            browser.page?.focus(step: step)
            browser.wait { browser.ask("return document.hasFocus() && document.activeElement.id") as? String == field }
            browser.page?.unfocus()
            browser.wait { browser.ask("return document.hasFocus()") as? Bool == false }
        }
    }

    func testComposedTextReachesTheFieldOfThePage() throws {
        let browser = try browser(showing: "form", width: 400, height: 200, scale: 2), page = try XCTUnwrap(browser.page)
        XCTAssertNil(page.field)
        page.focus()
        browser.click(75, 20)
        browser.wait { page.field != nil }
        let start = try XCTUnwrap(page.field?.caret.minX)
        XCTAssertLessThan(start, 10)
        page.compose("に")
        XCTAssertEqual(page.composed, "に")
        page.commit("日本")
        browser.wait { browser.messages.last?.fields["typed"] == "日本" }
        browser.wait { (page.field?.caret.minX ?? 0) > start + 10 }
        XCTAssertEqual(page.composed, "")
        page.compose("´")
        page.key("'", text: "", flags: 16)
        XCTAssertEqual(page.composed, "´")
        page.key("e", text: "é", flags: 16)
        browser.wait { browser.messages.last?.fields["typed"] == "日本é" }
        XCTAssertEqual(page.composed, "")
        browser.view.run("document.activeElement.blur()", completion: nil)
        browser.wait { page.field == nil }
    }

    func testAFrameAndASandboxedPageHaveNoOrigin() throws {
        let browser = try Browser()
        browser.load("frame")
        browser.wait { browser.log.contains("finished") && !browser.messages.isEmpty }
        XCTAssertEqual(browser.messages, [PlatformWebMessage(body: ["event": "ready", "raw": "undefined"], isMainFrame: false, origin: PlatformWebOrigin(scheme: "site", host: "pages", port: nil))])
        _ = browser.take()
        browser.messages = []
        browser.load("box")
        browser.wait()
        XCTAssertEqual(browser.messages, [PlatformWebMessage(body: ["event": "boxed"], isMainFrame: true, origin: nil)])
    }

    func testDialogsAreAnsweredAndTextIsFound() throws {
        let browser = try Browser()
        browser.load("ask")
        browser.wait()
        XCTAssertTrue(browser.log.contains("confirm Sure?"))
        XCTAssertEqual(browser.messages.first?.fields, ["event": "trueobject"])
        _ = browser.take()
        browser.load("two")
        browser.wait()
        for (text, isFound) in [("words", true), ("zebra", false)] {
            var answer: Bool?
            browser.view.find(text, backwards: false) { answer = $0 }
            browser.wait { answer != nil }
            XCTAssertEqual(answer, isFound)
        }
    }

    func testStoresAreSeparateAndAPrivateOneKeepsNothing() throws {
        let id = UUID()
        func value(_ store: PlatformWebStore, writes: Bool) throws -> String? {
            let browser = try Browser(store: store)
            browser.load("two")
            browser.wait()
            if writes { _ = browser.ask("localStorage.setItem('key', 'kept')") }
            return browser.ask("return String(localStorage.getItem('key'))") as? String
        }
        XCTAssertEqual(try value(.profile(id), writes: true), "kept")
        XCTAssertEqual(try value(.profile(id), writes: false), "kept")
        XCTAssertEqual(try value(.profile(UUID()), writes: false), "null")
        XCTAssertEqual(try value(.ephemeral, writes: true), "kept")
        XCTAssertEqual(try value(.ephemeral, writes: false), "null")
    }

    func testAPageIsDrawnInPixels() throws {
        let browser = try Browser()
        browser.page?.send("size", ["width": 300, "height": 120, "scale": 1.5])
        browser.load("two")
        browser.wait { browser.page?.picture.map { loom_image_width($0) == 300 && loom_image_height($0) == 120 } == true }
        XCTAssertEqual(browser.ask("return innerWidth") as? Int, 200)
    }

    func testALockedDownPageLoadsNothing() throws {
        let browser = try Browser { $0.enableLockdown(ephemeral: true) }
        browser.load("one")
        browser.wait("failed other false")
        XCTAssertEqual(browser.take(), ["failed other false"])
    }

    func testAHelperThatEndsFailsItsPagesAndTheNextPageStartsItAgain() throws {
        let browser = try browser(showing: "one")
        HostWebEngine.shared.send("quit")
        browser.wait("failed other true")
        browser.view.close()
        try self.browser(showing: "two").view.close()
    }

    private static func pageProcesses() -> [pid_t] {
        var parents: [pid_t: pid_t] = [:], pages: [pid_t] = []
        for name in (try? FileManager.default.contentsOfDirectory(atPath: "/proc")) ?? [] {
            guard let id = pid_t(name), let status = try? String(contentsOfFile: "/proc/\(name)/status", encoding: .utf8) else { continue }
            let fields = Dictionary(status.split(separator: "\n").compactMap { line in line.firstIndex(of: ":").map { (line[..<$0], line[line.index(after: $0)...].trimmingCharacters(in: .whitespaces)) } }, uniquingKeysWith: { first, _ in first })
            parents[id] = fields["PPid"].flatMap { pid_t($0) }
            if fields["Name"] == "WebKitWebProces" { pages.append(id) }
        }
        return pages.filter { page in sequence(first: page) { parents[$0] }.contains(getpid()) }
    }

    func testAPageWhoseProcessEndsAnswersItsSearch() throws {
        let browser = try browser(showing: "one"), pages = Self.pageProcesses()
        XCTAssertFalse(pages.isEmpty)
        for page in pages { kill(page, SIGSTOP) }
        var answers: [Bool] = []
        browser.view.find("a", backwards: false) { answers.append($0) }
        let next = try self.browser(showing: "two")
        defer { next.view.close() }
        XCTAssertEqual(answers, [])
        for page in pages { kill(page, SIGKILL) }
        browser.wait("failed other true")
        XCTAssertEqual(answers, [false])
    }

    func testAMissingHelperLeavesNoWebViews() {
        XCTAssertNil(HostWebViews.installed(environment: ["LOOM_WEBKIT": "/nowhere/loom-webkit"]))
    }

    func testThePagesKeepTheirDataInTheFolderOfTheAppAlsoAfterAnUpdate() throws {
        let files = FileManager.default, data = files.temporaryDirectory.appendingPathComponent("web-folder-\(UUID().uuidString)")
        defer { try? files.removeItem(at: data) }
        func folder(_ started: [String: String] = [:], of app: String? = "org.example.App") -> String? {
            HostWebViews.installed(app: app, data: data, environment: ["LOOM_WEBKIT": "/bin/sh"].merging(started) { $1 })?.folder
        }
        let own = data.appendingPathComponent("org.example.App/Web").path
        XCTAssertEqual(folder(), own)
        XCTAssertFalse(files.fileExists(atPath: data.path))
        for name in ["telegram", "org.example.Other"] {
            try files.createDirectory(at: data.appendingPathComponent(name + "/web"), withIntermediateDirectories: true)
            try Data(name.utf8).write(to: data.appendingPathComponent(name + "/web/cookies"))
        }
        XCTAssertEqual(folder(of: nil), data.appendingPathComponent("org.telegram.loom.desktop/Web").path)
        XCTAssertTrue(files.fileExists(atPath: data.appendingPathComponent("telegram/web").path))
        for started in [[:], ["FLATPAK_ID": "org.example.Other"]] {
            XCTAssertEqual(folder(started), own)
            XCTAssertEqual(files.contents(atPath: own + "/cookies"), Data("telegram".utf8))
            XCTAssertEqual((try files.attributesOfItem(atPath: own)[.posixPermissions] as? NSNumber)?.intValue, 0o700)
        }
        XCTAssertFalse(files.fileExists(atPath: data.appendingPathComponent("telegram/web").path))
        XCTAssertTrue(files.fileExists(atPath: data.appendingPathComponent("org.example.Other/web/cookies").path))
    }

    private func browser(showing page: String, width: Int? = nil, height: Int = 0, scale: Int = 1) throws -> Browser {
        let browser = try Browser()
        if let width { browser.page?.send("size", ["width": width, "height": height, "scale": scale]) }
        browser.load(page)
        browser.wait()
        _ = browser.take()
        return browser
    }

    func testALateYesDoesntUndoAReload() throws {
        let browser = try browser(showing: "one")
        browser.allows = { $0?.lastPathComponent == "two" ? nil : true }
        browser.load("two")
        browser.wait("decide two")
        browser.view.reload()
        browser.held[0](true)
        browser.wait()
        XCTAssertEqual(browser.ask("return document.title") as? String, "One")
        XCTAssertEqual(browser.view.url?.lastPathComponent, "one")
        XCTAssertEqual(browser.log.filter { $0 == "started" }.count, 1)
    }

    func testARefusedPartKeepsTheOldAddress() throws {
        let browser = try browser(showing: "one")
        browser.allows = { _ in false }
        browser.load("one#part")
        browser.wait("decide one")
        _ = browser.ask("return 1")
        XCTAssertEqual(browser.take(), ["address one#part", "decide one", "address one"])
        XCTAssertNil(browser.view.url?.fragment)
    }

    private static func serve() throws -> (Process, String) {
        let server = Process(), output = Pipe()
        server.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        server.arguments = ["-c", """
            import http.server
            class Page(http.server.BaseHTTPRequestHandler):
                def do_GET(self):
                    self.send_response(302 if self.path == "/first" else 200)
                    self.send_header("Location", "/second")
                    self.send_header("Content-Type", "text/html")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
            server = http.server.HTTPServer(("127.0.0.1", 0), Page)
            print(server.server_port, flush=True)
            server.serve_forever()
            """]
        server.standardOutput = output
        try server.run()
        let port = String(decoding: output.fileHandleForReading.availableData, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        return (server, "http://127.0.0.1:\(port)")
    }

    func testABareAddressKeepsItsTokenAndFollowsThePage() throws {
        let (server, site) = try Self.serve()
        defer { server.terminate() }
        for address in ["\(site)?user=1", "\(site)#data=1", "\(site.replacingOccurrences(of: "http", with: "HTTP"))/a"] {
            let browser = try browser(showing: "one")
            browser.tokens = []
            let load = browser.view.load(PlatformWebRequest(URL(string: address)!))
            browser.wait()
            XCTAssertTrue(browser.tokens.last.map { $0 === load } ?? false, address)
            _ = browser.take()
            browser.view.run("location.href = '/other'", completion: nil)
            browser.wait()
            XCTAssertFalse(browser.tokens.last.map { $0 === load } ?? true, address)
            XCTAssertEqual(browser.view.url?.absoluteString, "\(site)/other")
        }
    }

    func testAStopDuringTheQuestionOfARedirectCancelsTheLoad() throws {
        let (server, site) = try Self.serve()
        defer { server.terminate() }
        let browser = try browser(showing: "one")
        browser.allows = { $0?.lastPathComponent == "second" ? nil : true }
        browser.load("first", from: site)
        browser.wait("decide second")
        browser.view.stopLoading()
        browser.wait { browser.log.contains { $0.hasPrefix("failed") } }
        XCTAssertEqual(browser.take(), ["address first", "decide first", "started", "address second", "decide second", "address one", "failed cancelled false"])
    }

    func testALinkDoesntTakeTheTokenOfTheNextLoad() throws {
        let browser = try browser(showing: "one")
        browser.allows = { $0?.lastPathComponent == "two" ? nil : true }
        browser.view.run("document.getElementById('link').click()", completion: nil)
        browser.wait("decide two link")
        browser.tokens = []
        browser.held[0](true)
        let load = browser.load("ask")
        browser.wait { browser.log.contains("title Ask") }
        XCTAssertTrue(browser.tokens.last.map { $0 === load } ?? false, "\(browser.log)")
        XCTAssertEqual(browser.tokens.filter { $0 === load }.count, 1)
        XCTAssertEqual(browser.view.url?.lastPathComponent, "ask")
    }

    func testClosingAtAnyTimeIsQuiet() throws {
        for delay in [0, 0.02, 0.1, 0.4] {
            let browser = try Browser()
            browser.load("one")
            Self.turn(for: delay)
            browser.view.close()
            _ = browser.take()
            Self.turn(for: 0.2)
            XCTAssertEqual(browser.log, [])
        }
    }
}

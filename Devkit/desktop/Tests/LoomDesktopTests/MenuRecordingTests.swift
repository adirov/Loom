@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class MenuRecordingTests: DocumentsCase {
    private final class Origin {}

    private struct Style {
        var hover = false, outside = false, submenus = false, blocks = false, inside = false

        init(_ name: String) {
            switch name {
            case "app": inside = true
            case "document": (outside, submenus, blocks) = (true, true, true)
            case "hover": hover = true
            default: XCTFail("an unknown style: \(name)")
            }
        }
    }

    private static let modifiers: [String: UInt32] = ["shift": 1, "ctrl": 18, "alt": 4, "cmd": 24]
    private var rows: Document!
    private var (reached, began, ended) = (0.0, 0.0, 0.0)
    private var clock: Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e9 }
    private var style: Style!
    private var menu: LoomMenuPresenter?
    private var origins: [String: Origin] = [:]
    private var pointer = CGPoint.zero
    private var happened: [String] = []
    private var answer: (([LoomMenuEntry]) -> Void)?

    override func setUpWithError() throws {
        prepareDesktopText()
        try super.setUpWithError()
        PressFades.areInstant = true
    }

    override func tearDownWithError() throws {
        LoomMenuPresenter.closeAll()
        (menu, answer) = (nil, nil)
        try super.tearDownWithError()
    }

    func testMenusFollowTheRecording() throws {
        try EventRecording.replay("menus", attempts: 4) { event in
            let wait = event.at - reached
            var late = false
            if event.kind == "open" {
                try open(event)
                began = clock
            } else {
                if wait > 0 {
                    RunLoop.main.run(until: Date(timeIntervalSinceNow: ended + wait - clock))
                    late = clock - began - wait > 0.1
                    began = clock
                }
                try perform(event)
            }
            (reached, ended) = (event.at, clock)
            draw(after: 1)
            defer { happened = [] }
            return RecordedState(happened: happened, values: state(), late: late)
        }
    }

    private func perform(_ event: RecordedEvent) throws {
        func text(_ name: String) throws -> String { try XCTUnwrap(event.text(name), name) }
        func send(_ kinds: [UInt32], button: UInt32 = 0, held: UInt32 = 0) throws {
            pointer = CGPoint(x: try XCTUnwrap(event.number("x")), y: try XCTUnwrap(event.number("y")))
            for kind in kinds { mouse(kind, Float(pointer.x), Float(pointer.y), kind == 0 ? held : button, 1, 0) }
        }
        switch event.kind {
        case "wait": break
        case "menu":
            page?.runtime.set("kind", .string(try text("rows")))
            style = try Style(text("style"))
        case "move": try send([0])
        case "drag": try send([0], held: 1)
        case "down": try send([0, 1])
        case "up": try send([2])
        case "secondary": try send([0, 1, 2], button: 1)
        case "scroll":
            try send([])
            LoomDesktop.scroll(Float(pointer.x), Float(pointer.y), Float(event.number("dx") ?? 0), Float(event.number("dy") ?? 0), true, modifiers: 0)
        case "key": try press(text("key"), event.texts("modifiers").reduce(0) { $0 | (Self.modifiers[$1] ?? 0) })
        case "type": for letter in try text("text") { typeText(0, session: 0, text: String(letter)) }
        case "focus": XCTAssertEqual(page?.focus(on: try text("id")), true)
        case "update", "loaded": page?.send(event.kind == "update" ? "renew" : "bring", [.string(try text("rows"))])
        default: XCTFail("an unknown kind of event: \(event.kind)")
        }
    }

    private func open(_ event: RecordedEvent) throws {
        LoomMenuPresenter.closeAll()
        size = CGSize(width: try XCTUnwrap(event.number("width")), height: try XCTUnwrap(event.number("height")))
        rows = try LoomCompiler.compile(event.texts("menu").joined(separator: "\n"))
        try write("prelude", "")
        try write("page", event.texts("loom").joined(separator: "\n"))
        var options = ["--prelude", path("prelude")]
        if event.value("rightToLeft") as? Bool == true {
            let mock = folder.appendingPathComponent("page.mirrored.json")
            try "{\"direction\": \"rtl\"}".write(to: mock, atomically: true, encoding: .utf8)
            options += ["--mock", mock.path]
        }
        try start("page", options)
        (origins, menu, answer, happened) = (["root": Origin()], nil, nil, [])
        Desktop.layers.first?.opens = { [unowned self] name, arguments in
            hear(name, arguments.first?.asList ?? [])
            return true
        }
    }

    private func hear(_ name: String, _ values: [Value]) {
        switch name {
        case "menu": show(values, at: pointer)
        case "open": if let button = frame("opener") { show(values, at: CGPoint(x: button.minX, y: button.maxY), under: button) }
        case "update": menu?.update(source: origins["root"]!, entries: entries(values))
        case "loaded":
            let answer = answer
            self.answer = nil
            answer?(entries(values))
        default: happened.append(name)
        }
    }

    private func show(_ values: [Value], at point: CGPoint, under button: CGRect? = nil) {
        guard let screen = page, let stage = Desktop.window.stage, let view = stage.view(of: screen), let rows, let style else { return XCTFail("The page has a window") }
        let context = LoomUIContext(theme: .light, localize: { $0 })
        menu?.close()
        let menu = LoomMenuPresenter(entries: entries(values), style: .init(backdrop: .veil, dark: false, fill: .white, consumeOutsideClick: style.outside, keyboardSubmenus: style.submenus),
                                     appearMode: style.hover ? .hover : .click) { items in
            LoomView(document: rows, context: context, initialState: ["items": items], trust: .app, rendersInitially: false)
        }
        (menu.rootSource, menu.blocksParentInput, menu.betterInside, menu.staysAtTrigger) = (origins["root"], style.blocks, style.inside, button != nil)
        menu.onPick = { [unowned self] path in happened.append("pick " + path.map(String.init).joined(separator: " ")) }
        menu.onHover = { [unowned self] path, _ in happened.append("hover " + path.map(String.init).joined(separator: " ")) }
        menu.onClose = { [unowned self] in happened.append("close") }
        self.menu = menu
        let event = stage.pointerEvent(at: point, like: view.pressTapEvent)
        stage.screen.makeWay()
        guard style.hover, let button else { return menu.show(event: event, from: view) }
        let anchor = LoomHostView(frame: button)
        anchor.isEventLess = true
        view.addSubview(anchor)
        menu.show(event: event, from: anchor)
    }

    private func entries(_ values: [Value]) -> [LoomMenuEntry] {
        values.map { value in
            let fields = value.fields ?? [:], source = fields["source"]?.asString
            func flag(_ name: String) -> Bool { fields[name] == .bool(true) }
            var entry = LoomMenuEntry(title: fields["title"]?.asString ?? "", enabled: fields["enabled"] != .bool(false), separator: flag("separator"), key: fields["key"]?.asString ?? "",
                                      submenu: entries(fields["items"]?.asList ?? []), data: value, hovers: flag("hover"))
            (entry.id, entry.inert, entry.picksWithSubmenu) = (fields["id"] ?? .null, flag("header"), flag("picks"))
            if let source {
                origins[source] = origins[source] ?? Origin()
                entry.source = origins[source]
            }
            if flag("late") {
                entry.loadSubmenu = { [unowned self] answer in
                    happened.append("load")
                    self.answer = answer
                }
            }
            return entry
        }
    }

    private func element(_ id: String) -> Element? {
        var found: Element?
        page?.runtime.root.forEachDescendant { if $0.style.id == id { found = found ?? $0 } }
        return found
    }

    private func frame(_ id: String) -> CGRect? {
        guard let screen = page, let view = Desktop.window.stage?.view(of: screen), let element = element(id) else { return nil }
        return view.convert(view.rect(of: element), to: nil)
    }

    private func state() -> [(key: String, value: String)] {
        var values: [(key: String, value: String)] = []
        func written(_ r: CGRect) -> String { [r.minX, r.minY, r.width, r.height].map { EventRecording.number(Double($0)) }.joined(separator: " ") }
        if let field = (page?.isRustTyping == true ? page?.rustFieldElement : page?.painter.field?.element)?.style.id { values.append(("focus", EventRecording.quoted(field))) }
        if let note = page?.runtime.value(of: "note")?.asString, !note.isEmpty { values.append(("note", EventRecording.quoted(note))) }
        if let offset = element("list")?.scrollOffset.y, offset != 0 { values.append(("list", EventRecording.number(Double(offset)))) }
        for (index, level) in (menu?.levels ?? []).enumerated() {
            let view = level.content, panel = level.surface.panel, box = panel.convert(panel.bounds, to: nil), count = level.entries.count
            values.append(("menu.\(index)", written(box)))
            let lit = (0..<count).filter { view.element(id: "lit.\($0)") != nil }
            if !lit.isEmpty { values.append(("menu.\(index).lit", lit.map(String.init).joined(separator: " "))) }
            for row in 0..<count {
                guard let element = view.element(id: (level.entries[row].separator ? "line." : "menu.") + "\(row)") else { continue }
                let shown = view.convert(view.rect(of: element), to: nil).intersection(box)
                if !shown.isNull, shown.width > 0, shown.height > 0 { values.append(("menu.\(index).row.\(row)", written(shown))) }
            }
        }
        return values
    }
}

import CLoomHost
import Foundation

enum Desktop {
    static var retitle: (String) -> Void = { loom_host_title($0) }
    static var running: (@escaping () -> Bool) -> Bool = { $0() }
    static var steps: [Options.Step] = []
    static var element: String?
    static var tree: URL?
    static var ahead = 0.0
    private static let gameFrame = 1.0 / 60
    private static var shownAt = 0.0
    private static var nextFrame: Double?
    private static var playsUntil: Double?
    static var draw: ((Double) -> Void)?
    static var drawsFrames = false
    static var tick: (() -> Double)?
    static var pause: ((Double) -> Void)?
    static var problem: Error?

    static func now(at hostTime: Double) -> Double {
        if let nextFrame { ahead = nextFrame - hostTime }
        nextFrame = nil
        shownAt = hostTime + ahead
        return shownAt
    }

    static func wait(_ seconds: Double, at index: Int) {
        let end = playsUntil ?? shownAt + seconds
        if screen?.playsGame == true, end - shownAt > gameFrame {
            (playsUntil, nextFrame) = (end, shownAt + gameFrame)
            steps.insert(.wait(seconds), at: index + 1)
        } else if playsUntil != nil {
            (playsUntil, nextFrame) = (nil, end)
        } else {
            ahead += seconds
        }
    }

    static func run(_ screen: Screen, _ options: Options) throws -> Bool {
        Desktop.screen = screen
        steps = screen.fixtureSteps + options.steps
        element = options.element
        tree = options.tree
        let width = Float(screen.initialSize.width), height = Float(screen.initialSize.height)
        listen()
        GlassHost.capturing = options.shot != nil
        PressFades.areInstant = options.shot != nil
        defer { PressFades.areInstant = false }
        if let shot = options.shot {
            #if LOOM_CAPTURE
            problem = nil
            let captured = loom_host_capture(shot, width, height, Float(options.scale), { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                                         { scroll($0, $1, $2, $3, $4) }, { key($0, $1, $2) }, { index in
                deliverReplies()
                guard Int(index) < Desktop.steps.count else {
                    if Int(index) == Desktop.steps.count, index > 0 { return true }
                    saveTree()
                    cutPicture()
                    return false
                }
                perform(Desktop.steps[Int(index)], at: Int(index))
                return true
            })
            if let problem { throw problem }
            return captured
            #else
            throw Failure("this build cannot capture \(shot)")
            #endif
        } else {
            let title = screen.title
            main.start(at: options.place.flatMap(WindowPlace.init(contentsOf:)), minimumSize: options.minimumSize)
            defer { keepPlace(in: options.place) }
            return running {
                loom_host_run(title, width, height, { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                              { scroll($0, $1, $2, $3, $4) }, { key($0, $1, $2) })
            }
        }
    }

    private static func keepPlace(in file: URL?) {
        guard let file, let place = main.place else { return }
        do { try place.write(to: file) } catch { Log.warn("cannot keep the place of the window: \(error)") }
    }
}

func frame(_ width: Float, _ height: Float, _ scale: Float, _ time: Double) {
    let size = CGSize(width: Double(width), height: Double(height))
    Desktop.size = size
    if let draw = Desktop.draw { return draw(Double(scale)) }
    let now = Desktop.now(at: time)
    Desktop.drawsFrames = true
    PointerLock.frame(scale: Double(scale))
    Desktop.stage?.arrange(in: size, scale: Double(scale), time: now)
    Desktop.arrange(in: size, scale: Double(scale), time: now)
    guard let screen = Desktop.screen else { return }
    screen.frame(size, scale: Double(scale), time: now)
    _ = PointerLock.active
    if Desktop.screen === screen { Desktop.followPopoverAnchors(in: size, at: now) }
    Desktop.stopLeftTimers()
}

func mouse(_ kind: UInt32, _ x: Float, _ y: Float, _ button: UInt32, _ clicks: UInt32, _ modifiers: UInt32) {
    if kind == 4 {
        Desktop.stage?.settlePress()
        Desktop.screen?.settlePress()
        return
    }
    var p = CGPoint(x: Double(x), y: Double(y))
    if let look = PointerLock.active {
        guard let spot = look.route(kind, p, button: button) else { return }
        p = spot
    }
    Desktop.trackPopovers(at: kind < 3 ? p : nil, held: kind == 0 && button == 1)
    if kind == 1 { Desktop.leavePopovers(at: p) }
    if Desktop.stage?.takesMouse(kind, p, button: button, clicks: clicks, modifiers: modifiers) == true { return }
    guard let screen = Desktop.screen else { return }
    let selected = Desktop.stage?.isTyping == true ? screen.selectedText : nil
    defer { if kind == 0 || button == 0 { Desktop.stage?.yieldTyping(to: screen, selected: selected) } }
    switch kind {
    case 0: screen.move(p, held: button == 1, modifiers: modifiers)
    case 1:
        screen.down(p, button: button, clicks: Int(clicks), modifiers: modifiers)
        PointerLock.current?.start(at: p)
    case 2: screen.up(p, button: button, clicks: Int(clicks), modifiers: modifiers)
    default: screen.exit()
    }
}

func scroll(_ x: Float, _ y: Float, _ dx: Float, _ dy: Float, _ precise: Bool) {
    if let look = PointerLock.active { return look.scroll(dx: Double(dx), dy: Double(dy), precise: precise) }
    let p = CGPoint(x: Double(x), y: Double(y))
    Desktop.leavePopovers(at: p)
    if Desktop.stage?.scrollsPane(at: p, dx: Double(dx), dy: Double(dy), modifiers: loom_host_scroll_modifiers()) == true { return }
    if precise, Desktop.stage?.takesScroll(p, dx: Double(dx), dy: Double(dy)) == true { return }
    Desktop.wheel(p, dx: Double(dx), dy: Double(dy), precise: precise, modifiers: loom_host_scroll_modifiers())
}

func key(_ kind: UInt32, _ code: UInt32, _ modifiers: UInt32) {
    if kind == 0, Int(code) < Screen.keys.count {
        let name = Screen.keys[Int(code)]
        if PointerLock.takesKey(name, modifiers: modifiers) { return }
        if name == "menu" {
            if modifiers & 32 == 0 { Desktop.screen?.openFocusedMenu() }
            return
        }
        let isTyping = Desktop.stage?.takesTyping == true
        if !isTyping || !["a", "c", "x", "z"].contains(name), Desktop.screen?.takesShortcut(name, modifiers: modifiers) == true { return }
        if modifiers & 14 != 0 || isTyping || (name == "escape" && Desktop.screen?.editing == true), Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
        if Int(code) >= Screen.editKeys.count { return }
        if name == "escape", Desktop.card?.takesEscape(modifiers) == true { return }
        if Desktop.screen?.editing != true {
            if Desktop.screen?.takes(name, modifiers: modifiers) == true { return }
            if name == "escape", Desktop.back?() == true { return }
            if Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
            if name == "enter", Desktop.takesReturn() { return }
        }
        Desktop.screen?.key(name, modifiers: modifiers)
    }
}

func span(_ start: UInt32, _ end: UInt32) -> Range<Int>? { start == .max || end < start ? nil : Int(start)..<Int(end) }

private func cancelHostScroll() {
    guard Desktop.stage?.endScroll(.cancelled) != true else { return }
    _ = Desktop.liftScroll(cancelled: true)
    Desktop.screen?.cancelScroll()
}

func listen() {
    Desktop.followWindows()
    loom_host_text_input({ kind, session, start, end, text, from, to in
        let range = span(start, end), text = String(cString: text), selected = span(from, to)
        if Desktop.stage?.takesText(kind, session: session, range: range, text: text, selected: selected) == true { return }
        Desktop.screen?.edit(kind, session: session, range: range, text: text, selected: selected)
    }, { session, start, end in
        let range = span(start, end), rect = Desktop.stage?.caret(session, range) ?? range.flatMap { Desktop.screen?.caret(session, $0) }
        return LoomHostRect(x: Float(rect?.minX ?? 0), y: Float(rect?.minY ?? 0), w: Float(rect?.width ?? 0), h: Float(rect?.height ?? 0), found: rect != nil)
    }, { session, x, y in
        let point = CGPoint(x: Double(x), y: Double(y))
        return (Desktop.stage?.index(session, point) ?? Desktop.screen?.index(session, point)).map(UInt32.init) ?? .max
    })
    loom_host_on_drop({ Desktop.screen?.files.append(String(cString: $0)) }, { kind, x, y in
        let p = CGPoint(x: Double(x), y: Double(y))
        switch kind {
        case 0: Desktop.screen?.dragFiles(to: p)
        case 1: Desktop.screen?.dropFiles(at: p)
        default: Desktop.screen?.dragFiles(to: nil)
        }
    })
    loom_host_access { id, part, action, value, text in
        Desktop.screen?.perform(id, part: part, action: action, value: value, text: String(cString: text))
    }
    loom_host_on_key_up { Desktop.screen?.keyUp(String(cString: $0)) }
    loom_host_on_glide { Desktop.screen?.glide(CGPoint(x: Double($0), y: Double($1)), dx: Double($2), dy: Double($3)) ?? false }
    loom_host_on_lift { Desktop.stage?.endScroll(.ended) == true || Desktop.liftScroll() || Desktop.screen?.lift() == true }
    loom_host_on_scroll_start(cancelHostScroll)
    loom_host_on_scroll_cancel(cancelHostScroll)
    loom_host_on_pinch { kind, x, y, magnification in
        guard let phase = Screen.Pinch(rawValue: kind) else { return }
        if let look = PointerLock.active { return look.pinch(by: Double(magnification), phase) }
        Desktop.screen?.pinch(CGPoint(x: Double(x), y: Double(y)), by: Double(magnification), phase)
    }
}

#if LOOM_CAPTURE
private func deliverReplies() {
    for _ in 0..<4 { _ = RunLoop.main.run(mode: .default, before: .distantPast) }
}

func saveTree() {
    guard let file = Desktop.tree, let screen = Desktop.layers.last?.document ?? Desktop.screen else { return }
    let hosted = Desktop.stage?.screen === screen ? Desktop.stage?.embeddedScreens ?? [] : []
    do { try screen.elementTree(with: hosted).write(to: file) } catch { Desktop.problem = Desktop.problem ?? error }
}

func cutPicture() {
    guard let id = Desktop.element, let screen = Desktop.holder(of: id) else { return }
    do {
        let cut = try screen.elementCut(id, scale: GlassHost.scale)
        loom_host_cut(UInt32(cut.x), UInt32(cut.y), UInt32(cut.width), UInt32(cut.height))
    } catch {
        loom_host_cut(0, 0, 0, 0)
        Desktop.problem = Desktop.problem ?? error
    }
}

func perform(_ step: Options.Step, at index: Int) {
    func press(_ x: Double, _ y: Double, _ secondary: Bool) {
        for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, Float(x), Float(y), secondary, 1) }
    }
    switch step {
    case let .click(x, y): press(x, y, false)
    case let .tap(id):
        do {
            guard let p = try Desktop.holder(of: id)?.tapPoint(id) else { return }
            press(Double(p.x), Double(p.y), false)
        } catch {
            Desktop.problem = Desktop.problem ?? error
        }
    case let .select(from, to, clicks):
        for (kind, p) in [(0, from), (1, from), (3, to), (2, to)] as [(UInt32, CGPoint)] { loom_host_send_mouse(kind, Float(p.x), Float(p.y), false, clicks) }
    case let .menu(x, y): press(x, y, true)
    case let .mouse(kind, x, y):
        if kind == 1 { loom_host_send_mouse(0, Float(x), Float(y), false, 1) }
        loom_host_send_mouse(kind, Float(x), Float(y), false, 1)
    case let .hover(x, y): loom_host_send_mouse(0, Float(x), Float(y), false, 1)
    case let .scroll(x, y, dx, dy): loom_host_send_scroll(Float(x), Float(y), Float(dx), Float(dy))
    case let .swipe(x, y, dx): loom_host_send_swipe(Float(x), Float(y), Float(dx))
    case let .pinch(x, y, scale): loom_host_send_pinch(Float(x), Float(y), Float(scale))
    case let .type(text): for character in text { _ = loom_host_send_key(String(character), true, false) }
    case let .preedit(text, start, end): loom_host_send_text(1, text, start, end)
    case let .commit(text): loom_host_send_text(0, text, .max, .max)
    case let .key(name): if !loom_host_send_key(HostKeystroke.name(name), false, false) { Log.warn("unknown key \(name)") }
    case let .keyDown(name): if !loom_host_send_key(HostKeystroke.name(name), false, true) { Log.warn("unknown key \(name)") }
    case let .keyUp(name): if !loom_host_send_key_up(HostKeystroke.name(name)) { Log.warn("unknown key \(name)") }
    case let .handle(name, arguments):
        if Desktop.document?.runtime.handle(name, arguments) == false { Desktop.problem = Desktop.problem ?? Failure("unknown handler \(name)") }
    case let .fill(id, text):
        if Desktop.document?.fill(id, text) == false { Desktop.problem = Desktop.problem ?? Failure("cannot type into #\(id)") }
    case let .scrollFirst(distance): Desktop.document?.scrollFirst(by: distance)
    case let .files(x, y, paths, released): loom_host_send_files(Float(x), Float(y), paths.joined(separator: "\n"), released)
    case let .wait(seconds):
        Desktop.wait(seconds, at: index)
        Desktop.pause?(seconds)
    }
}
#endif

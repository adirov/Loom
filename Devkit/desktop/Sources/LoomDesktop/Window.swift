import CLoomHost
import Foundation
import LoomCore
import LoomRenderer

enum Desktop {
    static var retitle: (String) -> Void = { loom_host_title($0) }
    static var shield: (Bool) -> Void = { loom_host_shield($0) }
    static var signal: () -> Void = { loom_host_signal() }
    #if os(Android)
    static var leave: (() -> Void)? = { loom_android_leave() }
    #else
    static var leave: (() -> Void)?
    #endif
    static var move: (UInt32) -> Void = { loom_host_move_window($0) }
    static var drag: () -> Void = { loom_host_drag_window() }
    static var stayOnTop: (UInt32, Bool) -> Void = { loom_host_stay_on_top($0, $1) }
    static var limit: (UInt32, LoomWindowLimits) -> Void = { loom_host_limit_window($0, $1.hosted) }
    static var running: (@escaping () -> Bool) -> Bool = { $0() }
    private static let hostWillTerminate = Notification.Name("LoomDesktop.hostWillTerminate")
    static var willTerminate = hostWillTerminate
    static var steps: [Options.Step] = []
    static var element: String?
    static var tree: URL?
    static var ahead: Double {
        get { RenderWindows.ahead }
        set { RenderWindows.ahead = newValue }
    }
    private static let gameFrame = 1.0 / 60
    private static var shownAt = 0.0
    static var nextFrame: Double?
    private static var playsUntil: Double?
    static var draw: ((Double) -> Void)?
    static var drawsFrames: Bool {
        get { RenderWindows.drawsFrames }
        set { RenderWindows.drawsFrames = newValue }
    }
    static var tick: (() -> Double)?
    static var pause: ((Double) -> Void)?
    static var problem: Error?

    static func beginShot() { Shot.begin(drivesTimers: pause == nil) }

    static func now(at hostTime: Double) -> Double {
        let hostTime = Shot.start == nil ? hostTime : 0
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
        if options.shot != nil, Shot.start == nil { Shot.begin(at: LoomHostClock.now, date: Date().timeIntervalSince1970, drivesTimers: pause == nil) }
        GlassHost.capturing = options.shot != nil
        PressFades.areInstant = options.shot != nil
        Screen.rustWheelRolls = options.shot == nil
        Screen.rollsWheel = options.shot == nil
        defer {
            Shot.end()
            Screen.rollsWheel = false
            PressFades.areInstant = false
        }
        if let shot = options.shot {
            #if LOOM_CAPTURE
            problem = nil
            let captured = loom_host_capture(shot, width, height, Float(options.scale), { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                                         { scroll($0, $1, $2, $3, $4) }, { key($0, $1, $2) }, { index in
                deliverReplies()
                guard Int(index) < Desktop.steps.count else {
                    let extra = Int(index) - Desktop.steps.count
                    if extra < 16, Desktop.stage?.awaitsPictures() == true || extra == 0 && index > 0 { return true }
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
            let file = options.hasExplicitSize ? nil : options.place
            main.start(at: file.flatMap(WindowPlace.init(contentsOf:)), minimumSize: options.minimumSize)
            let finish = file.map { file in main.keepPlace { try $0.write(to: file) } }
            drivesFrames = true
            defer {
                drivesFrames = false
                finish?()
            }
            return running {
                #if os(Windows)
                if file != nil, willTerminate == hostWillTerminate {
                    loom_window_observe({ _ in }, { NotificationCenter.default.post(name: Desktop.hostWillTerminate, object: nil) })
                }
                defer { loom_host_hold_main_queue(true) }
                #endif
                return loom_host_run(title, width, height, { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                                     { scroll($0, $1, $2, $3, $4) }, { key($0, $1, $2) })
            }
        }
    }
}

func frame(_ width: Float, _ height: Float, _ scale: Float, _ time: Double) {
    defer { RunLoopAlarm.follow() }
    let size = CGSize(width: Double(width), height: Double(height))
    #if os(Android)
    Desktop.stage?.window.coveredHeight = CGFloat(loom_host_content_inset_bottom())
    #endif
    Desktop.window.size = size
    SystemDisplay.followRenderer()
    RenderWindows.parts[RenderWindows.current.id] = nil
    if let draw = Desktop.draw { return draw(Double(scale)) }
    let now = Desktop.now(at: time)
    Shot.advance(to: now)
    Desktop.drawsFrames = true
    RenderWindows.followFocus()
    Desktop.stepFrames()
    Desktop.window.glide(at: now)
    PointerLock.frame(scale: Double(scale))
    Desktop.documents?.arrange(in: size, scale: Double(scale), time: now)
    Desktop.stage?.arrange(in: size, scale: Double(scale), time: now)
    guard let screen = Desktop.screen else { return }
    screen.frame(size, scale: Double(scale), time: now)
    _ = PointerLock.active
    if Desktop.screen === screen { Desktop.documents?.followAnchors(at: now) }
    LeftTimers.stop()
}

private var pressedButtons = Set<UInt32>()

func goBack() {
    guard pressedButtons.isEmpty, PointerLock.active == nil, Desktop.screen?.isComposingText != true, let stage = Desktop.stage, !stage.isComposingText else { return }
    if stage.takesBackAsEscape || Desktop.documents?.popover != nil {
        key(0, UInt32(Screen.editKeys.firstIndex(of: "escape") ?? 0), 0)
    } else {
        _ = stage.goBack()
    }
}

func mouse(_ kind: UInt32, _ x: Float, _ y: Float, _ button: UInt32, _ clicks: UInt32, _ modifiers: UInt32) {
    defer { RunLoopAlarm.follow() }
    if kind == 1 || kind == 2, button > 2 {
        if kind == 1, button == 3 { goBack() }
        return
    }
    if kind == 1 { pressedButtons.insert(button) } else if kind == 2 { pressedButtons.remove(button) }
    if kind == 0, button == 0 { pressedButtons = [] }
    LoomHostPointerButtons.followMouse(kind: kind, button: button)
    if kind == 4 {
        pressedButtons = []
        Desktop.stage?.settlePress()
        Desktop.screen?.settlePress()
        return
    }
    if kind == 1 { Desktop.window.stopGlide() }
    var p = CGPoint(x: Double(x), y: Double(y))
    if kind == 5 {
        Desktop.window.menu?.close()
        Desktop.documents?.leavePopovers(at: p)
        for open in [Desktop.screen].compactMap({ $0 }) + (Desktop.stage?.embeddedScreens ?? []) where open.showsMenu {
            open.down(p, button: 0, clicks: 1, modifiers: 0)
        }
        return
    }
    if let look = PointerLock.active {
        guard let spot = look.route(kind, p, button: button) else { return }
        p = spot
    }
    Desktop.documents?.track(at: kind < 3 ? p : nil, held: kind == 0 && button == 1)
    if kind == 1 { Desktop.documents?.leavePopovers(at: p) }
    let taken = Desktop.stage?.takesMouse(kind, p, button: button, clicks: clicks, modifiers: modifiers) == true
    if button == 2 { Desktop.window.tookWheelPress = kind == 1 && (taken || Desktop.screen?.showsMenu == true) }
    if taken { return }
    guard let screen = Desktop.screen else { return }
    let selected = Desktop.stage?.isTyping == true ? screen.selectedText : nil
    defer { if kind == 0 || button == 0 { Desktop.stage?.yieldTyping(to: screen, selected: selected) } }
    let drawn = Desktop.stage?.drawn(p, held: kind == 2 || (kind == 0 && button == 1)) ?? p
    func handle() {
        switch kind {
        case 0: screen.move(drawn, held: button == 1, modifiers: modifiers)
        case 1:
            let moves = button == 0 && Desktop.window.movesByBackground && screen.isBackground(at: drawn)
            screen.down(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
            PointerLock.current?.start(at: p)
            if moves, Desktop.window.isBorderless {
                if PointerLock.active == nil { Desktop.drag() }
            } else if moves {
                screen.up(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
                Desktop.move(clicks)
            }
        case 2: screen.up(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
        default: screen.exit()
        }
    }
    guard let stage = Desktop.stage else { return handle() }
    stage.handling(kind, p, button: button, clicks: clicks, modifiers: modifiers, handle)
}

func scroll(_ x: Float, _ y: Float, _ dx: Float, _ dy: Float, _ precise: Bool, modifiers: UInt32 = loom_host_scroll_modifiers()) {
    defer { RunLoopAlarm.follow() }
    if let look = PointerLock.active { return look.scroll(dx: Double(dx), dy: Double(dy), precise: precise) }
    let p = CGPoint(x: Double(x), y: Double(y))
    Desktop.window.scrolled(p, dx: Double(dx), dy: Double(dy), precise: precise)
    Desktop.documents?.leavePopovers(at: p)
    if !precise, Desktop.stage?.offersWheel(p, dx: Double(dx), dy: Double(dy), modifiers: modifiers) == true { return }
    if Desktop.stage?.scrollsPane(at: p, dx: Double(dx), dy: Double(dy), modifiers: modifiers) == true { return }
    if precise, Desktop.stage?.takesScroll(p, dx: Double(dx), dy: Double(dy), modifiers: modifiers) == true { return }
    let zooms = modifiers & 16 != 0, turnsPicture = { !precise && Desktop.stage?.turnsPicture(at: p, dx: Double(dx), dy: Double(dy), modifiers: modifiers) == true }
    if zooms, turnsPicture() { return }
    if Desktop.screen?.scroll(p, dx: Double(dx), dy: Double(dy), precise: precise, modifiers: modifiers) != true, !precise, !zooms { _ = turnsPicture() }
}

func key(_ kind: UInt32, _ code: UInt32, _ modifiers: UInt32) {
    defer { RunLoopAlarm.follow() }
    Desktop.window.stopGlide()
    if kind == 1 { Desktop.stage?.changesModifiers(to: modifiers) }
    if kind == 0, Int(code) < Screen.keys.count {
        let name = Screen.keys[Int(code)], isReturn = name == "enter"
        if isReturn || modifiers & 30 == 0 && name != "escape", LoomTypingHold.keeps(isReturn: isReturn, { key(kind, code, modifiers) }) { return }
        defer { Desktop.stage?.forgetOfferedKey() }
        if name == "enter", Desktop.dropsReturn(isRepeat: modifiers & 32 != 0) { return }
        if PointerLock.takesKey(name, modifiers: modifiers) { return }
        if Desktop.stage?.menuTakesKey(name, modifiers: modifiers) == true { return }
        if name == "enter" || name == "space", Desktop.documents?.ignores(repeat: modifiers & 32 != 0) == true { return }
        if name == "menu" {
            if modifiers & 32 == 0, Desktop.stage?.openFocusedMenu() != true { Desktop.screen?.openFocusedMenu() }
            return
        }
        if Desktop.stage?.offersKey(name, modifiers: modifiers) == true { return }
        if name == "tab", Desktop.documents?.takesTab(modifiers) == true { return }
        let isTyping = Desktop.stage?.takesTyping == true
        if name == "space", modifiers & 30 == 0, isTyping || Desktop.screen?.editing == true { return typeText(0, session: 0, text: " ") }
        if !isTyping || !["a", "c", "x", "z"].contains(name), Desktop.screen?.takesShortcut(name, modifiers: modifiers) == true { return }
        if name == "escape" {
            if let screen = Desktop.screen, screen.keepsShortcuts { return screen.key(name, modifiers: modifiers) }
            if Desktop.screen?.cancelDrag() == true { return }
            if Desktop.documents?.takesEscape(modifiers) == true { return }
        }
        if let stage = Desktop.stage, stage.asksFocusedViewFirst, let screen = Desktop.screen, screen === stage.screen, screen.editing, name != "escape", Screen.fieldKey(name) != nil {
            return screen.key(name, modifiers: modifiers) { stage.takesKey(name, modifiers: modifiers) }
        }
        let windowFirst = modifiers & 14 != 0 || isTyping || name == "escape" || Int(code) >= Screen.editKeys.count
        if windowFirst, Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
        if name == "[" && modifiers & 28 == 16 && Desktop.stage?.isWriting != true && Desktop.screen?.isWriting != true || name == "left" && modifiers & 30 == 4 && !isTyping && Desktop.screen?.editing != true { return goBack() }
        if Int(code) >= Screen.editKeys.count { return }
        if Desktop.screen?.editing != true {
            if Desktop.screen?.takes(name, modifiers: modifiers) == true { return }
            if name == "escape" { Desktop.leave?() } else if !windowFirst, Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
            if name == "enter", Desktop.documents?.reader?.takesReturn() == true { return }
        }
        Desktop.screen?.key(name, modifiers: modifiers)
    }
}

func letterOffered(_ kind: UInt32, _ text: String) -> Bool {
    guard kind == 0 || kind == Screen.repeatedText, text.count == 1, let letter = text.first, letter.isLetter || letter.isNumber else { return false }
    defer { Desktop.stage?.forgetOfferedKey() }
    return Desktop.stage?.offersLetter(text.lowercased(), modifiers: (letter.isUppercase ? 1 : 0) | (kind == 0 ? 0 : 32)) == true
}

func typeText(_ kind: UInt32, session: UInt32, range: Range<Int>? = nil, text: String, selected: Range<Int>? = nil) {
    if kind == 0, session == 0, text.count > 1 { return text.forEach { typeText(kind, session: 0, text: String($0)) } }
    defer { RunLoopAlarm.follow() }
    if kind == 0 || kind == Screen.repeatedText, range == nil, !text.isEmpty, Desktop.stage?.mayMoveText != false, LoomTypingHold.keeps({ text.forEach { typeText(kind, session: 0, text: String($0)) } }) { return }
    if kind == 0, Desktop.stage?.isOffered(session) == true, !text.isEmpty, text.allSatisfy(\.isWhitespace), let space = Screen.keys.firstIndex(of: "space") {
        return key(0, UInt32(space), 0)
    }
    if letterOffered(kind, text) || Desktop.stage?.menuTakesText(kind, text) == true { return }
    if Desktop.stage?.takesText(kind, session: session, range: range, text: text, selected: selected) == true { return }
    Desktop.screen?.edit(kind, session: session, range: range, text: text, selected: selected)
}

func keyUp(_ name: String) {
    if LoomTypingHold.hasTyped, LoomTypingHold.keeps({ keyUp(name) }) { return }
    Desktop.screen?.releaseFieldKey(name)
    if Desktop.stage?.offersKeyUp(name.count == 1 ? name.lowercased() : name) != true { Desktop.screen?.keyUp(name) }
}

func span(_ start: UInt32, _ end: UInt32) -> Range<Int>? { start == .max || end < start ? nil : Int(start)..<Int(end) }

private func cancelHostScroll() {
    Desktop.window.stopGlide()
    guard Desktop.stage?.endScroll(.cancelled) != true else { return }
    Desktop.screen?.cancelScroll()
}

func listen() {
    Desktop.followWindows()
    loom_host_text_input({ kind, session, start, end, text, from, to in
        Desktop.window.stopGlide()
        typeText(kind, session: session, range: span(start, end), text: String(cString: text), selected: span(from, to))
    }, { session, start, end in
        let rect = span(start, end).map { Desktop.stage?.caret(session, $0) ?? Desktop.screen?.caret(session, $0) } ?? Desktop.stage?.fieldFrame(session) ?? Desktop.screen?.fieldFrame(session)
        return LoomHostRect(x: Float(rect?.minX ?? 0), y: Float(rect?.minY ?? 0), w: Float(rect?.width ?? 0), h: Float(rect?.height ?? 0), found: rect != nil)
    }, { session, x, y in
        let point = CGPoint(x: Double(x), y: Double(y))
        return (Desktop.stage?.index(session, point) ?? Desktop.screen?.index(session, point)).map(UInt32.init) ?? .max
    })
    loom_host_on_drop({ Desktop.screen?.files.append(String(cString: $0)) }, { kind, x, y in
        defer { RunLoopAlarm.follow() }
        let p = CGPoint(x: Double(x), y: Double(y))
        switch kind {
        case 0: Desktop.screen?.dragFiles(to: p)
        case 1: Desktop.screen?.dropFiles(at: p)
        default: Desktop.screen?.dragFiles(to: nil)
        }
    })
    loom_host_on_drop_content { hasText, text, hasPicture, type, count in
        var bytes = [UInt8](repeating: 0, count: count)
        let picture = loom_host_drop_picture(&bytes, count) ? DraggedContent.Picture(mimeType: String(cString: type), data: Data(bytes)) : .unread
        Desktop.screen?.carry(DraggedContent(text: hasText ? String(cString: text) : nil, picture: hasPicture ? picture : nil))
    }
    loom_host_access { id, part, action, value, text in
        defer { RunLoopAlarm.follow() }
        Desktop.screen?.perform(id, part: part, action: action, value: value, text: String(cString: text))
    }
    loom_host_on_key_up { keyUp(String(cString: $0)) }
    loom_host_on_glide { Desktop.screen?.glide(CGPoint(x: Double($0), y: Double($1)), dx: Double($2), dy: Double($3)) ?? false }
    loom_host_on_lift { Desktop.window.lift() }
    loom_host_on_scroll_start(cancelHostScroll)
    loom_host_on_scroll_cancel(cancelHostScroll)
    loom_host_on_pinch { kind, x, y, magnification in pinched(.magnify, kind, x, y, magnification) }
    loom_host_on_turn { kind, x, y, degrees in pinched(.rotate, kind, x, y, degrees) }
    loom_host_on_finger { finger($0, $1, $2) }
    loom_host_on_wheel_press { scrolls(at: CGPoint(x: Double($0), y: Double($1))) }
}

private func document(at p: CGPoint, wheel: Bool = false) -> (screen: Screen, point: CGPoint, isInScroll: Bool)? {
    guard PointerLock.active == nil, let screen = Desktop.screen, !screen.showsMenu else { return nil }
    return Desktop.stage?.document(at: p, wheel: wheel) ?? (screen, Desktop.stage?.drawn(p, held: false) ?? p, false)
}

func scrolls(at p: CGPoint) -> Bool { !Desktop.window.tookWheelPress && document(at: p, wheel: true).map { $0.screen.scrolls(at: $0.point, isInScroll: $0.isInScroll) } == true }

private var fingerDrag = LoomFingerDrag()

func finger(_ kind: UInt32, _ x: Float, _ y: Float) -> Bool {
    func send(_ kind: UInt32, _ p: CGPoint, button: UInt32 = 0, clicks: UInt32 = 1) { mouse(kind, Float(p.x), Float(p.y), button, clicks, 0) }
    guard let event = LoomFingerDrag.Event(rawValue: kind) else { return false }
    if event == .down { Desktop.window.stopGlide() }
    let steps = fingerDrag.follow(event, at: CGPoint(x: Double(x), y: Double(y))) { document(at: $0).map { $0.screen.fingerReach(at: $0.point, isInScroll: $0.isInScroll) } ?? .scrolls }
    for step in steps {
        switch step {
        case let .press(p, lifts):
            let pressed = lifts ? document(at: p)?.screen : nil
            send(1, p)
            pressed?.liftHeldRow()
        case let .move(p): send(0, p, button: 1, clicks: 0)
        case let .menu(p): for kind: UInt32 in 1...2 { send(kind, p, button: 1) }
        case let .release(p):
            send(2, p)
            send(3, CGPoint(x: -1, y: -1), clicks: 0)
        case .cancel: for kind: UInt32 in [4, 3] { send(kind, CGPoint(x: -1, y: -1), clicks: 0) }
        }
    }
    return fingerDrag.isClaimed
}

private func pinched(_ gesture: LoomEventKind, _ kind: UInt32, _ x: Float, _ y: Float, _ amount: Float) {
    guard let phase = Screen.Pinch(rawValue: kind) else { return }
    if let look = PointerLock.active {
        if gesture == .rotate { look.twist(by: Double(amount), phase) } else { look.pinch(by: Double(amount), phase) }
        return
    }
    let p = CGPoint(x: Double(x), y: Double(y))
    guard Desktop.stage?.offersPinch(gesture, p, by: Double(amount), phase) != true else { return }
    if gesture == .rotate { Desktop.screen?.twist(p, by: Double(amount), phase) } else { Desktop.screen?.pinch(p, by: Double(amount), phase) }
}

#if LOOM_CAPTURE
private func deliverReplies() {
    for _ in 0..<4 { _ = RunLoop.main.run(mode: .default, before: .distantPast) }
}

func saveTree() {
    guard let file = Desktop.tree, let screen = Desktop.document else { return }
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

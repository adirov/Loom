import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
#if os(Linux) || os(Windows)
import LoomNavigation
import LoomUI

extension Palette {
    init(_ theme: LoomTheme) throws {
        try self.init(file: nil, name: theme.isDark ? "Night" : "Day")
        adopt(theme.colors.compactMapValues(Ink.init), fonts: theme.fontSizes)
    }
}

extension Ink {
    init?(_ color: LoomColor) {
        guard let parts = color.components, parts.count == 4 else { return nil }
        self.init(Double(parts[0]), Double(parts[1]), Double(parts[2]), Double(parts[3]))
    }

    var text: String { "#" + String(UInt64(packed) + 0x1_0000_0000, radix: 16).dropFirst() }
}

extension Images {
    func wear(_ theme: LoomTheme) {
        wear(icons: theme.icons, pictures: theme.images.map { images in
            { name in
                guard let image = images(name) else { return nil }
                let row = image.width * 4
                let pixels = image.bytesPerRow == row && image.pixels.count == row * image.height ? image.pixels
                    : (0..<image.height).flatMap { image.pixels[$0 * image.bytesPerRow..<$0 * image.bytesPerRow + row] }
                return (pixels, image.width, Double(max(1, theme.imageScale ?? System.backingScale)))
            }
        })
    }
}

struct PinchedView {
    weak var view: LoomHostView?
}

extension Screen: LoomViewSurface {
    convenience init(_ request: LoomViewSurfaceRequest) throws {
        try self.init(document: request.document, title: request.document.title, size: .zero, state: request.state, rightToLeft: LoomNavigationStage.rightToLeft,
                      palette: Palette(request.context.theme), libraries: request.context.libraries, trust: request.trust, fallback: request.environment)
        maximumElements = request.context.maximumElements
        startsSourcesOnOpen = false
        paintsBackground = false
        keepsTheme = true
        images.wear(request.context.theme)
        images.hostHandles = { [weak self] name in self?.hostingView?.images?.handles(name) == true }
        hostTooltip = { [weak self] point in self?.hostingView?.hostTooltips(at: point) }
        images.hostSize = { [weak self] name in
            guard let view = self?.hostingView else { return nil }
            let scale = max(1, view.theme.imageScale ?? view.window?.backingScaleFactor ?? System.backingScale)
            return view.images?.imageSize(name, scale: scale)
        }
    }

    var measuresText: Bool { Desktop.drawsFrames }

    func focusInput(_ element: Element) -> Bool { !element.style.disabled && focus(element, selectAll: false) }

    func releasePointerLock() { PointerLock.end(on: self) }

    func showInputCaptureHint() {
        captureHintStart = clock.now
        loom_host_redraw()
    }

    func wear(_ theme: LoomTheme) {
        images.wear(theme)
        if let palette = try? Palette(theme) { wear(palette) }
        loom_host_redraw()
    }

    var hostingView: LoomView? { host as? LoomView }

    var measuresMedia: LoomNativeControlMeasure? {
        get { hostMeasure }
        set {
            hostMeasure = newValue
            let measure = newValue
            type.measureChild = measure.map { measure in { measure($0, $1.width) } }
        }
    }

    func conceal(_ element: Element, _ hidden: Bool) { painter.conceal(element, hidden) }
    func dragFiles(_ paths: [String]) -> Bool { Desktop.dragFiles(paths, from: self) }
    func press(_ element: Element, _ pressed: Bool) {
        if pressed { painter.presses.begin(element, at: clock.now, reducesMotion: reducesMotion) } else if painter.presses.target === element { painter.presses.end(at: clock.now) }
        loom_host_redraw()
    }

    func snapshot(scale: CGFloat) -> LoomPixelImage? {
        guard measuresText, let root = runtime.root else { return nil }
        return picture(of: root, in: CGRect(origin: .zero, size: hostingView?.frame.size ?? size), scale: scale)
    }

    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage? { picture(of: element, in: element.frame, scale: scale) }

    private func picture(of element: Element, in frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
        guard canCapture(element) else { return nil }
        let area = Area(CGRect(origin: .zero, size: frame.size)), painter = painter
        let look = painter.look(element)
        guard case let .drawn(width, height, texels) = PictureSheet().draw(frame.size, scale: Double(scale), with: painter, { canvas in
            var canvas = canvas
            canvas.t = canvas.t.moved(-Double(frame.minX), -Double(frame.minY))
            if !look.hidden { betweenFrames { painter.draw(element, look, canvas, area) } }
        }) else { return nil }
        return LoomBitmap.image(texels.flatMap { [$0.z, $0.y, $0.x, $0.w] }, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }

    var holdsSwipedRow: Bool { painter.swipes.open != nil }
    var isReordering: Bool { painter.reorder?.drag.isActive == true }
    var allowsSwipe: ((CGFloat) -> Bool)? {
        get { painter.swipes.allows }
        set { painter.swipes.allows = newValue }
    }

    func closeSwipedRow() {
        painter.swipes.close()
        loom_host_redraw()
    }

    var observesLiveScroll: Bool { hostingView?.observesLiveScroll == true }
    func liveScrolled(_ e: Element, started: Bool) { hostingView?.liveScrolled(e, started: started) }
    func isGliding(_ element: Element) -> Bool { glideOwner.map { $0.element === element && $0.time != nil } ?? false }
    func skipNextAppearances() { painter.transitions.quiet = true }
    func textLink(at point: CGPoint) -> (element: Element, target: String)? { link(at: point).map { ($0.0, $0.1) } }

    func stopGlide(of element: Element) {
        guard glideOwner?.element === element else { return }
        endGlide()
        endLiveScroll()
    }

    func shownShaderFrames(of element: Element) -> Int { painter.shownEffectFrames(element) }

    func pinRows(of source: LoomViewSurface?) { pinRows(to: source as? Screen) }

    var textRules: LoomSurfaceTextRules {
        get { selectionRules }
        set {
            selectionRules = newValue
            (maySelect, takesCopy) = (newValue.permits, newValue.copies)
            painter.selectionInk = newValue.color.map { color in { color($0).flatMap(Ink.init) } }
        }
    }

    var textSelection: LoomSurfaceSelection? {
        get {
            guard let selection = painter.selection, let element = selection.element else { return nil }
            return LoomSurfaceSelection(element, selection.text.units(selection.range))
        }
        set {
            painter.selection = newValue.flatMap { wanted in
                let text = type.selectable(wanted.element).text
                return text.bytes(wanted.range).map { TextSelection(wanted.element, text, $0) }
            }
            loom_host_redraw()
        }
    }

    func text(of element: Element) -> String? { element.kind == .text ? type.selectable(element).text : nil }
    func text(at point: CGPoint) -> LoomSurfaceText? {
        guard let (element, local) = hit(point, { $0.kind == .text }) else { return nil }
        let placed = type.selectable(element), marks = type.marks(element, at: local, slop: 1), link = marks.first { $0.link != nil && $0.shown > 0 }
        let frame = link.flatMap { link in type.links(element).first { $0.target == link.link && $0.frame.insetBy(dx: 0, dy: -1).contains(local) }?.frame }
        return LoomSurfaceText(element, word: placed.text.units(TextSelection.span(placed.text, placed.offset(local, under: true), .word)),
                               link: link?.link.map { ($0, view(frame ?? placed.area, of: element)) }, isConcealed: marks.contains { $0.spoiler && $0.shown == 0 })
    }

    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? {
        textActionHit(at: point).flatMap { hit in hit.element.map { (hit.action.id, hit.action.payload, view(hit.frame, of: $0), hit.action.cursor) } }
    }

    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? { picture(of: runtime.root, in: area, scale: scale) }
    func isLifted(_ element: Element) -> Bool { painter.flights?.holdsBack(element) == true }

    private func view(_ rect: CGRect, of element: Element) -> CGRect {
        let pose = window(element), corner = pose.apply(CGPoint(x: rect.minX, y: rect.minY)), far = pose.apply(CGPoint(x: rect.maxX, y: rect.maxY))
        return CGRect(x: min(corner.x, far.x), y: min(corner.y, far.y), width: abs(far.x - corner.x), height: abs(far.y - corner.y))
    }

    private func hostedText(_ spans: Value) -> HostedText? {
        guard let found = hostingView?.hostText(spans) else { return nil }
        if let known = hostedTexts[found.id], known.generation == found.generation { return known }
        if hostedTexts.count >= Self.hostedTextLimit { hostedTexts = [:] }
        let made = HostedText(found.layout, generation: found.generation, palette: painter.palette)
        hostedTexts[found.id] = made
        return made
    }

    func reveal(_ element: Element, animated: Bool) -> Bool {
        reveal(element)
        loom_host_redraw()
        return true
    }

    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        scroll(point, dx: Double(event.scrollingDeltaX), dy: Double(event.scrollingDeltaY), precise: event.hasPreciseScrollingDeltas)
    }

    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        let phase: Pinch = switch event.eventPhase {
        case .began: .began
        case .ended: .ended
        case .cancelled: .cancelled
        default: .changed
        }
        if let hostingView { (event as? LoomTrackedEvent)?.reached(hostingView) }
        return magnify(point, by: Double(event.magnification), phase)
    }

    private func pinchHost(at p: CGPoint, by magnification: Double, _ phase: Pinch) {
        guard let view = hostingView else {
            magnify(p, by: magnification, phase)
            return
        }
        let location = view.convert(p, to: nil)
        if phase == .began {
            let hit = view.window?.root.hitTest(location)
            let first = hit.flatMap { $0.isDescendant(of: view) ? $0 : nil } ?? view
            pinchPath = [PinchedView(view: first)]
        }
        let path = pinchPath.compactMap(\.view)
        if phase.isLast { pinchPath = [] }
        guard let first = path.first else { return }
        let event = DesktopStage.pinch(in: view.window, at: location, by: magnification, phase) { [weak self] in
            if phase == .began { self?.pinchPath.append(PinchedView(view: $0)) }
        }
        let connected = Array(sequence(first: first, next: \.nextResponder))
        first.magnify(with: event)
        path.first { view in !connected.contains { $0 === view } }?.magnify(with: event)
    }

    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        let modifiers = Self.mask(event.eventModifiers), clicks = max(1, event.clickCount)
        switch event.eventKind {
        case .moved, .entered: move(point, held: false, modifiers: modifiers)
        case .exited: exit(at: point)
        case .primaryDown: down(point, button: 0, clicks: clicks, modifiers: modifiers)
        case .primaryDragged: move(point, held: true, modifiers: modifiers)
        case .primaryUp: up(point, button: 0, clicks: clicks, modifiers: modifiers)
        case .scroll: return scroll(event, at: point)
        case .keyDown: return press(event.keyCode, modifiers: modifiers | (event.isARepeat ? 32 : 0))
        default: return false
        }
        return true
    }

    private func press(_ code: UInt16, modifiers: UInt32) -> Bool {
        guard let name = Self.keys.first(where: { LoomKeyNames.code(of: $0) == code }) else { return false }
        if takesShortcut(name, modifiers: modifiers) || takes(name, modifiers: modifiers) { return true }
        guard Self.editKeys.contains(name), editing || focused != nil else { return false }
        key(name, modifiers: modifiers)
        return true
    }

    func report(to view: LoomRuntimeDelegate) {
        host = view
        hostFocus = { [weak self] in self?.hostingView?.fieldFocused($0) }
        hostPinch = { [weak self] in self?.pinchHost(at: $0, by: $1, $2) }
        type.hostedText = { [weak self] in self?.hostedText($0) }
        isHeldFromCapture = { [weak self] in self?.hostingView.map { view in sequence(first: view as LoomHostView) { $0.superview }.contains(where: \.preventsCapture) } == true }
        glideStarted = { [weak self] in self?.hostingView?.onGlidePath?($0) }
        images.host = { [weak self] name, size in self?.hostingView.flatMap { DesktopStage.holding($0)?.picture(name, size, of: $0) } }
        emitted = { [weak self, weak view] name, arguments in
            guard let self, let view else { return false }
            view.loomRuntime(self.runtime, emitted: name, args: arguments)
            return true
        }
        needsFlush = { [weak self, weak view] in
            if let self { view?.loomRuntimeNeedsFlush(self.runtime) }
        }
    }
}

private final class FlightDeck: LoomFlightHost {
    private let screen: Screen

    init?(_ screen: Screen?) {
        guard let screen else { return nil }
        self.screen = screen
    }

    func launch(_ launch: LoomFlightLaunch) -> Bool {
        guard !screen.reducesMotion else { return false }
        if let source = launch.conceals { source.isHidden = true }
        screen.top.openFlights().launch(launch, picture: launch.snapshot.flatMap { FlightPicture($0) }, conceals: nil, from: screen) { launch.conceals?.isHidden = false }
        return true
    }

    func cancel(_ id: String, animated: Bool) { screen.cancelFlight(id, animated: animated) }
    func isPending(_ id: String) -> Bool { screen.isFlightPending(id) }
    func isLanding(_ id: String) -> Bool { screen.isFlightLanding(id) }
}

final class DesktopStage: LoomWindowSystem {
    private final class Input: LoomTrackedEvent {
        var eventKind: LoomEventKind
        weak var eventWindow: LoomHostWindow?
        var eventPhase: LoomEventPhase = []
        var eventMomentum: LoomEventPhase = []
        var eventModifiers: LoomModifierFlags = []
        var rawScrollDelta: (x: Double, y: Double, count: Int) = (0, 0, 0)
        let timestamp = LoomHostMotion.now()
        let locationInWindow: CGPoint
        let eventNumber = 0
        var clickCount = 0
        let deltaX: CGFloat = 0, deltaY: CGFloat = 0
        var scrollingDeltaX: CGFloat = 0, scrollingDeltaY: CGFloat = 0
        let hasPreciseScrollingDeltas = true, isDirectionInvertedFromDevice = true
        var magnification: CGFloat = 0
        let rotation: Float = 0
        var keyCode: UInt16 = 0
        let isARepeat = false
        var characters: String?
        var charactersIgnoringModifiers: String? { characters }
        var onReach: ((LoomHostView) -> Void)?

        func reached(_ view: LoomHostView) { onReach?(view) }

        init(_ kind: LoomEventKind, in window: LoomViewWindow?, at point: CGPoint) {
            (eventKind, eventWindow, locationInWindow) = (kind, window, point)
        }
    }

    private static let chrome = Result { try LoomCompiler.compile(source) }
    private static let source = """
    meta background = "clear"
    state views = []
    ZStack(alignment: .topLeading) {
        for view in views key view.id {
            ZStack(alignment: .topLeading) {
                if view.fill != "" { Rect().fill(view.fill).frame(width: view.width, height: view.height).margin(leading: view.left, top: view.top).accessibility(role: "none") }
                if view.picture != "" { Image(view.picture).tint(view.tint).frame(width: view.pictureWidth, height: view.pictureHeight).margin(leading: view.left + view.pictureX, top: view.top + view.pictureY).accessibility(role: "none") }
                if view.text != "" { Text(view.text).fontSize(view.fontSize).underline().color(view.ink).lineLimit(1).frame(height: view.textHeight).background(view.paper).margin(leading: view.textX, top: view.textY) }
                if view.hosts { Media(view.id).frame(width: view.width / view.scaleX, height: view.height / view.scaleY).scale(x: view.scaleX, y: view.scaleY).anchor(.topLeading).margin(leading: view.left, top: view.top) }
            }.frame(width: view.clipWidth, height: view.clipHeight).cornerRadius(view.radius).clip().rotation(view.turn).opacity(view.opacity).margin(leading: view.x, top: view.y)
        }
    }.fillWidth().fillHeight()
    """

    private final class Picture {
        let id = loom_image_create()
        private(set) weak var shown: LoomPixelImage?

        func show(_ image: LoomPixelImage) {
            guard shown !== image else { return }
            shown = image
            _ = PicturePixels.show(image, as: id)
        }

        deinit { loom_image_close(id) }
    }

    private struct Asked: Hashable {
        let source: ObjectIdentifier
        let name: String
        let width: Int
        let height: Int
        let scale: Int
    }

    private final class Loaded {
        let source: LoomImageSource
        var picture: Picture?
        var request: LoomImageRequest?
        var turn = 0

        init(_ source: LoomImageSource) { self.source = source }

        deinit { request?.cancel() }
    }

    private struct Placed {
        let id: String
        let fill: LoomColor
        let document: LoomView?
        var picture: (image: LoomPixelImage, frame: CGRect, tint: LoomColor?)?
        var pane: PlacedPane?
        let frame: CGRect
        var scale = CGSize(width: 1, height: 1)
        let clip: CGRect
        let radius: CGFloat
        let opacity: Double
        var turn = 0.0
    }

    let window: LoomViewWindow
    let screen: Screen
    private var hosted: [String: Screen] = [:]
    private var pictures: [String: Picture] = [:]
    private var loaded: [Asked: Loaded] = [:]
    private var turn = 0
    private var painted: [String: UInt32] = [:]
    private weak var hoveredPane: PaintedPane?
    private weak var pressedPane: PaintedPane?
    private var order: [LoomView] = []
    private var shown: Value?
    private var scrolling = false
    private var isActive = false
    private var cancelRest: () -> Void = {}
    private var panes: [ObjectIdentifier: PlacedPane] = [:]
    private weak var typedView: LoomHostView?
    private weak var editedView: LoomView?
    private var session: UInt32 = 0

    init(_ window: LoomViewWindow, title: String) throws {
        self.window = window
        window.title = title
        screen = try Screen(document: Self.chrome.get(), title: title, size: window.root.frame.size, state: [:])
        screen.embedded = { [weak self] in self?.hosted[$0] }
        screen.keyScreen = { [weak self] in self?.keyScreen }
        screen.images.host = { [weak self] name, _ in (self?.pictures[name]?.id ?? self?.painted[name]).map { HostPicture(id: $0) } }
        window.system = self
    }

    deinit { panes.values.forEach { $0.unplace() } }

    static func install() {
        LoomView.makeSurface = { request in
            do {
                return try Screen(request)
            } catch {
                Log.warn("\(error)")
                return nil
            }
        }
        LoomTypesetEditor.copiesText = { Screen.copy($0) }
        if LoomPictureBackends.current == nil { LoomPictureBackends.current = PicturePixels() }
        if let palette = try? Palette(file: nil, name: "Day") { LoomTextShapers.current = LabelShaper(palette) }
        LoomHostMotion.now = { LoomHostClock.now + Desktop.ahead }
        LoomHostMotion.onNeedsFrame = { loom_host_redraw() }
        LoomFlights.host = { FlightDeck(holding($0)?.screen) }
        LoomView.releasePointerLocks = { PointerLock.end() }
        LoomModalMorph.beep = { Screen.beep() }
    }

    func show() {
        Desktop.stage = self
        Desktop.begin(with: Desktop.Layer(document: screen, card: nil))
        Desktop.back = { [weak self] in self?.takesKey("escape", modifiers: 0) ?? false }
    }

    private static var embedded = LoomWeakSet<DesktopStage>()
    fileprivate static func holding(_ view: LoomView) -> DesktopStage? { holding(view.window) }
    private static func holding(_ window: LoomHostWindow?) -> DesktopStage? { embedded.live.first { $0.window === window } ?? Desktop.stage }

    func embed() -> Screen {
        Self.embedded.insert(self)
        screen.arranged = { [weak self] in self?.arrange(in: $0, scale: $1, time: $2) }
        return screen
    }

    var isTyping: Bool { editing != nil }
    var takesTyping: Bool { isTyping && Desktop.screen?.showsMenu != true }

    func yieldTyping(to screen: Screen, selected: String?) {
        if isTyping, let text = screen.selectedText, text != selected { window.makeFirstResponder(nil) }
    }

    private var editing: (view: LoomView, input: LoomDocumentTextInput)? {
        guard Desktop.screen?.editing != true, let view = window.focusedTextInput, let input = view.documentTextInput else { return nil }
        return (view, input)
    }

    private func followText() {
        let view = window.focusedTextInput
        guard editedView !== view else { return }
        editedView = view
        if view != nil { order.compactMap { $0.surface as? Screen }.forEach { $0.unfocus() } }
    }

    private func edited(_ asked: UInt32) -> (view: LoomView, input: LoomDocumentTextInput)? {
        guard asked != 0, asked == session, let editing, editing.view === typedView else { return nil }
        return editing
    }

    private func edit(_ input: LoomDocumentTextInput, _ sent: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) -> Bool {
        let kind = sent == Screen.repeatedText ? 0 : sent, none = NSRange(location: NSNotFound, length: 0), place = range.map { NSRange($0) } ?? none
        let isComposing = input.markedRange.location != NSNotFound
        if [0, 1, 4].contains(kind), !isComposing, Desktop.screen?.painter.hostMenu != nil { return false }
        defer { loom_host_redraw() }
        if text.isEmpty, range == nil, [0, 1].contains(kind) {
            if isComposing { input.mark("", selecting: none, replacing: none) }
            return true
        }
        switch kind {
        case 0: input.insert(text, replacing: place)
        case 1: input.mark(text, selecting: selected.map { NSRange($0) } ?? none, replacing: place)
        case 2: input.unmark()
        case 4: input.paste(text)
        default: range.map { input.select(NSRange($0)) }
        }
        return true
    }

    private func publish(_ input: LoomDocumentTextInput, of view: LoomView) {
        let caret = view.convert(input.rect(for: input.selection)?.rect ?? .zero, to: nil), selection = input.selection, marked = input.markedRange
        let isComposing = marked.location != NSNotFound
        loom_host_field(session, input.string, false, UInt32(selection.location), UInt32(NSMaxRange(selection)), isComposing ? UInt32(marked.location) : .max, isComposing ? UInt32(NSMaxRange(marked)) : .max,
                        Float(caret.minX), Float(caret.minY), Float(caret.width), Float(caret.height))
    }

    func index(_ asked: UInt32, _ point: CGPoint) -> Int? {
        edited(asked).map { $0.input.index(at: $0.view.convert(point, from: nil)) }
    }

    private var keyScreen: Screen? {
        if let screen = order.lazy.compactMap({ $0.surface as? Screen }).last(where: \.showsMenu) { return screen }
        if let view = window.focusTarget as? LoomView ?? (window.focusTarget as? LoomViewInput)?.view, view.window === window { return view.surface as? Screen }
        return order.last { $0.acceptsFocus && !$0.passesThroughUnpainted && $0.superview?.isHidden == false }?.surface as? Screen
    }

    private func follow(_ size: CGSize) {
        guard window.root.frame.size != size else { return }
        if arranged {
            window.inLiveResize = true
            resizeEnd?.cancel()
            let end = DispatchWorkItem { [weak self] in self?.window.inLiveResize = false }
            resizeEnd = end
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.resizePause, execute: end)
        }
        window.root.frame.size = size
    }

    func arrange(in size: CGSize, scale: Double, time: Double) {
        defer { arranged = true }
        window.backingScaleFactor = CGFloat(scale)
        host = Desktop.window
        SimpleLayer.screenScale = CGFloat(scale)
        follow(size)
        let input = LoomPortableInput.shared
        (input.isActive, input.reducesMotion) = (Screen.isWindowActive(), LoomStandardLibrary.reduceMotion)
        LoomHostMotion.advance(to: LoomHostMotion.now())
        for view in order { view.advanceScrolling() }
        followText()
        LoomView.updateWaiting()
        follow(active: Screen.isWindowActive())
        var placed: [Placed] = []
        screen.isShielded = isExcluded
        collect(window.root, at: .zero, clip: CGRect(origin: .zero, size: size), radius: 0, opacity: 1, into: &placed)
        place(placed.compactMap { item in item.pane.map { ($0, item.frame, item.clip) } }, scale: CGFloat(scale))
        hosted = [:]
        order = []
        var drawn: [String: Picture] = [:]
        painted = [:]
        let views = placed.map { item -> Value in
            let id = item.id
            var hosts = false, pictureFrame = CGRect.zero
            if let shown = item.picture {
                let picture = pictures[id] ?? Picture()
                picture.show(shown.image)
                drawn[id] = picture
                pictureFrame = shown.frame
            }
            if let picture = (item.pane as? PaintedPane)?.picture {
                painted[id] = picture
                pictureFrame = CGRect(origin: .zero, size: item.frame.size)
            }
            if let view = item.document {
                view.updateIfPending()
                if view.paintsDocument, let surface = view.surface as? Screen {
                    surface.passesThroughNonInteractive = view.passesThroughUnpainted || view.passesThroughNonInteractive
                    surface.routesKeys = view.routesKeys
                    surface.routesShortcutKeys = view.routesShortcutKeys
                    surface.isAccessibilityHidden = view.hidesElementsFromAccessibility
                    hosted[id] = surface
                    order.append(view)
                    hosts = true
                }
            }
            let ink = Ink(item.fill) ?? .clear
            func number(_ value: CGFloat) -> Value { .double(Double(value)) }
            let fields: [String: Value] = [
                "id": .string(id), "hosts": .bool(hosts), "fill": .string(ink.a > 0 ? ink.text : ""), "opacity": .double(item.opacity), "turn": .double(item.turn), "radius": number(item.radius),
                "x": number(item.clip.minX), "y": number(item.clip.minY), "clipWidth": number(item.clip.width), "clipHeight": number(item.clip.height),
                "picture": .string(drawn[id] == nil && painted[id] == nil ? "" : id), "tint": item.picture?.tint.flatMap(Ink.init).map { .string($0.text) } ?? .null,
                "pictureX": number(pictureFrame.minX), "pictureY": number(pictureFrame.minY), "pictureWidth": number(pictureFrame.width), "pictureHeight": number(pictureFrame.height),
                "left": number(item.frame.minX - item.clip.minX), "top": number(item.frame.minY - item.clip.minY), "width": number(item.frame.width), "height": number(item.frame.height),
                "scaleX": number(item.scale.width), "scaleY": number(item.scale.height),
            ]
            return .record(fields.merging(writing(over: item)) { field, _ in field })
        }
        pictures = drawn
        turn += 1
        loaded = loaded.filter { turn - $0.value.turn < Self.keptTurns }
        screen.nested = screen.nested.filter { entry in hosted[entry.key] === entry.value }
        let next = Value.list(views)
        if shown != next {
            shown = next
            screen.show(["views": next])
        }
        if LoomHostMotion.isRunning { loom_host_redraw() }
    }

    private func place(_ next: [(pane: PlacedPane, frame: CGRect, clip: CGRect)], scale: CGFloat) {
        guard !next.isEmpty || !panes.isEmpty else { return }
        let before = panes
        panes = Dictionary(next.map { (ObjectIdentifier($0.pane), $0.pane) }, uniquingKeysWith: { first, _ in first })
        for (id, pane) in before where panes[id] == nil { pane.unplace() }
        func pixels(_ rect: CGRect) -> CGRect { CGRect(x: rect.minX * scale, y: rect.minY * scale, width: rect.width * scale, height: rect.height * scale) }
        for (pane, frame, clip) in next { pane.place(pixels(frame), clip: pixels(clip), in: Desktop.window.id) }
    }

    func follow(active: Bool) {
        defer { isActive = active }
        if active, !isActive { (window.focusTarget as? PlacedPane)?.takeFocus(step: 0) }
    }

    private func entersPane(back: Bool) -> Bool {
        guard keyScreen?.focused == nil, let pane = window.focusTarget as? PlacedPane ?? order(of: window.root).first(where: { panes[ObjectIdentifier($0)] != nil }) else { return false }
        pane.takeFocus(step: back ? -1 : 1)
        return true
    }

    private func order(of view: LoomHostView) -> [PlacedPane] { (view as? PlacedPane).map { [$0] } ?? view.subviews.flatMap(order) }

    private static func scaled(_ rect: CGRect, _ scale: CGSize) -> CGRect { CGRect(x: rect.minX * scale.width, y: rect.minY * scale.height, width: rect.width * scale.width, height: rect.height * scale.height) }

    private func collect(_ view: LoomHostView, at origin: CGPoint, scale outer: CGSize = CGSize(width: 1, height: 1), clip: CGRect, radius: CGFloat, opacity: Double, into placed: inout [Placed]) {
        let frame = Self.scaled(view.shownFrame, outer).offsetBy(dx: origin.x, dy: origin.y), opacity = opacity * view.shownOpacity
        let scale = CGSize(width: outer.width * view.shownScale.width, height: outer.height * view.shownScale.height)
        guard !view.isHidden, opacity > 0 else { return }
        if !(view is LoomView) { view.layoutIfNeeded() }
        let radius = view.cornerRadius > 0 ? view.cornerRadius : radius
        let own = frame.intersection(clip)
        var raisedDocument: Placed?
        defer { raisedDocument.map { placed.append($0) } }
        if !own.isNull, own.width > 0, own.height > 0 {
            if view.preventsCapture { screen.isShielded = true }
            let radius = own == frame ? radius : 0
            if let raised = view as? LoomView, raised.contentLayer.zPosition > 0 {
                placed.append(Placed(id: Self.id(raised.contentLayer), fill: view.shownColor, document: nil, frame: frame, scale: scale, clip: own, radius: radius, opacity: opacity))
                raisedDocument = Placed(id: Self.id(view), fill: .clear, document: raised, frame: frame, scale: scale, clip: own, radius: radius, opacity: opacity)
            } else {
                placed.append(Placed(id: Self.id(view), fill: view.shownColor, document: view as? LoomView, pane: view as? PlacedPane, frame: frame, scale: scale, clip: own, radius: radius, opacity: opacity))
            }
        }
        let inner = view.masksToBounds ? own : clip
        guard !inner.isNull else { return }
        if let view = view as? LoomLayerView { collect(view.hosted, at: frame.origin, scale: scale, clip: inner, radius: 0, opacity: opacity, into: &placed) }
        for child in view.paintedSubviews { collect(child, at: frame.origin, scale: scale, clip: inner, radius: inner.size == child.frame.size ? radius : 0, opacity: opacity, into: &placed) }
        for layer in view.paintedOverlays { collect(layer, at: frame.origin, scale: scale, clip: inner, radius: 0, opacity: opacity, into: &placed) }
    }

    private static let keptTurns = 120
    private static let resizePause = 0.25
    private var arranged = false
    private weak var host: HostWindow?
    private var isExcluded = false
    private var resizeEnd: DispatchWorkItem?

    func picture(_ name: String, _ size: CGSize, of view: LoomView) -> HostPicture? {
        guard let source = view.images, source.handles(name) else { return nil }
        let scale = window.backingScaleFactor
        let asked = Asked(source: ObjectIdentifier(source), name: source.contentIdentity(name), width: Int(size.width.rounded()), height: Int(size.height.rounded()), scale: Int((scale * 100).rounded()))
        if let known = loaded[asked] {
            known.turn = turn
            return known.picture.map { HostPicture(id: $0.id, scale: Double(max(1, scale))) }
        }
        let entry = Loaded(source)
        entry.turn = turn
        loaded[asked] = entry
        entry.request = source.loadImage(name, size: size, scale: scale) { [weak entry] image, _ in
            let show = {
                guard let entry else { return }
                entry.picture = image.map { image in
                    let picture = entry.picture ?? Picture()
                    picture.show(image)
                    return picture
                }
                loom_host_redraw()
            }
            if Thread.isMainThread { show() } else { DispatchQueue.main.async(execute: show) }
        }
        return entry.picture.map { HostPicture(id: $0.id, scale: Double(max(1, scale))) }
    }

    private static func id(_ object: AnyObject) -> String { "view\(UInt(bitPattern: ObjectIdentifier(object)))" }

    private func collect(_ layer: SimpleLayer, at origin: CGPoint, scale outer: CGSize = CGSize(width: 1, height: 1), clip: CGRect, radius: CGFloat, opacity: Double, into placed: inout [Placed]) {
        let frame = Self.scaled(layer.shownFrame, outer).offsetBy(dx: origin.x, dy: origin.y), opacity = opacity * layer.shownOpacity
        let scale = CGSize(width: outer.width * layer.shownScale.width, height: outer.height * layer.shownScale.height), picture = layer.paintedPicture.map { (image: $0.image, frame: Self.scaled($0.frame, scale), tint: $0.tint) }
        guard !layer.isHidden, opacity > 0 else { return }
        let radius = layer.cornerRadius > 0 ? layer.cornerRadius : radius, own = frame.intersection(clip)
        let shown = layer.masksToBounds || picture.map { CGRect(origin: .zero, size: frame.size).insetBy(dx: -0.01, dy: -0.01).contains($0.frame) } != false ? own : clip
        if !shown.isNull, shown.width > 0, shown.height > 0, picture != nil || (layer.paintedFill?.alpha ?? 0) > 0 {
            placed.append(Placed(id: Self.id(layer), fill: layer.paintedFill ?? .clear, document: nil, picture: picture, frame: frame, clip: shown, radius: shown == frame ? radius : 0, opacity: opacity,
                                 turn: atan2(Double(layer.affineTransform.b), Double(layer.affineTransform.a)) * 180 / .pi))
        }
        let inner = layer.masksToBounds ? own : clip
        guard !inner.isNull else { return }
        if let host = (layer as? LoomLayerHostRootLayer)?.host { collect(host.view, at: frame.origin, scale: scale, clip: inner, radius: 0, opacity: opacity, into: &placed) }
        for child in layer.paintedSublayers { collect(child, at: frame.origin, scale: scale, clip: inner, radius: 0, opacity: opacity, into: &placed) }
    }

    var embeddedScreens: [Screen] { order.compactMap { $0.surface as? Screen } }

    func holder(of id: String) -> Screen? { embeddedScreens.last { $0.hasElement(id) } }

    func isOccluded(_: LoomViewWindow) -> Bool? { host.flatMap { loom_window_hidden($0.id) ? true : nil } }
    func visibleScreenFrame(of _: LoomViewWindow) -> CGRect? { nil }
    func isFullScreen(_: LoomViewWindow) -> Bool? { host?.place.map { $0.state == .fullScreen } }

    func titleChanged(of window: LoomViewWindow) {
        screen.title = window.title
        if let host, host.screen === screen { host.perform { Desktop.retitle(window.title) } }
    }

    func setCaptureExclusion(_ rect: CGRect?, of _: LoomViewWindow) -> Bool {
        if isExcluded != (rect != nil) {
            isExcluded.toggle()
            LoomHostMotion.requestFrame()
        }
        #if os(Windows)
        return true
        #else
        return !isExcluded
        #endif
    }

    func takesKey(_ name: String, modifiers: UInt32) -> Bool {
        if name == "tab", modifiers & 14 == 0, !isTyping, entersPane(back: modifiers & 1 != 0) { return true }
        guard let code = LoomKeyNames.code(of: name) else { return false }
        let event = Input(.keyDown, in: window, at: window.mouseLocationOutsideOfEventStream)
        event.keyCode = code
        if name.count == 1 { event.characters = modifiers & 1 != 0 ? name.uppercased() : name }
        event.eventModifiers = Screen.flags(name == "tab" ? modifiers & ~16 : modifiers)
        return window.send(event)
    }

    private func pane(at p: CGPoint) -> PaintedPane? {
        guard !panes.isEmpty, Desktop.screen === screen, screen.painter.menu == nil, screen.painter.hostMenu == nil else { return nil }
        return window.root.hitTest(p) as? PaintedPane
    }

    private func paneTakesMouse(_ kind: UInt32, _ p: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) -> Bool {
        let hit = kind < 3 ? pressedPane ?? pane(at: p) : nil
        if let left = hoveredPane, left !== hit { left.mouse(3, at: left.convert(p, from: nil), button: 0, clicks: 0, modifiers: modifiers) }
        if kind == 1, let focused = window.focusTarget as? PaintedPane, focused !== hit { window.makeFirstResponder(nil) }
        guard let hit else {
            hoveredPane = nil
            return false
        }
        if hoveredPane !== hit { screen.exit() }
        hoveredPane = hit
        if kind == 1 {
            pressedPane = hit
            screen.blurAll()
            window.makeFirstResponder(hit)
        } else if kind == 2 {
            pressedPane = nil
        }
        window.mouseLocationOutsideOfEventStream = p
        hit.mouse(kind, at: hit.convert(p, from: nil), button: button, clicks: clicks, modifiers: modifiers)
        loom_cursor(hit.cursor)
        return true
    }

    private func writing(over item: Placed) -> [String: Value] {
        let typed = (item.pane as? PaintedPane).flatMap { $0 === window.focusTarget && $0.text?.isSecret == false ? $0.text : nil }
        let caret = (typed?.caret ?? .zero).offsetBy(dx: item.frame.minX - item.clip.minX, dy: item.frame.minY - item.clip.minY)
        return [
            "text": .string(typed?.composed ?? ""), "fontSize": .double(typed?.fontSize ?? 13), "ink": .string(typed?.ink.text ?? ""), "paper": .string(typed?.paper.text ?? ""),
            "textX": .double(Double(caret.minX)), "textY": .double(Double(caret.minY)), "textHeight": .double(Double(caret.height)),
        ]
    }

    private var typing: (pane: PaintedPane, text: PaneText)? {
        guard screen.painter.menu == nil, screen.painter.hostMenu == nil, let pane = window.focusTarget as? PaintedPane, pane.window === window, let text = pane.text else { return nil }
        return (pane, text)
    }

    func publishText(on screen: Screen) -> Bool {
        let editing = editing, typing = typing
        guard screen === self.screen, let view: LoomHostView = editing?.view ?? typing?.pane else {
            typedView = nil
            session = 0
            return false
        }
        if typedView !== view || session == 0 {
            typedView = view
            session = Screen.nextSession()
        }
        if let editing {
            publish(editing.input, of: editing.view)
            return true
        }
        guard let (pane, text) = typing else { return false }
        let caret = pane.convert(text.caret, to: nil), length = UInt32(text.isSecret ? 0 : text.composed.utf16.count)
        loom_host_field(session, text.isSecret ? "" : text.composed, text.isSecret, length, length, length == 0 ? .max : 0, length == 0 ? .max : length,
                        Float(caret.minX), Float(caret.minY), Float(caret.width), Float(caret.height))
        return true
    }

    func caret(_ asked: UInt32, _ range: Range<Int>? = nil) -> CGRect? {
        if let edited = edited(asked) { return edited.input.rect(for: range.map { NSRange($0) } ?? edited.input.selection).map { edited.view.convert($0.rect, to: nil) } }
        guard asked != 0, asked == session, let (pane, text) = typing else { return nil }
        return pane.convert(text.caret, to: nil)
    }

    func takesText(_ kind: UInt32, session asked: UInt32, range: Range<Int>? = nil, text: String, selected: Range<Int>? = nil) -> Bool {
        if let edited = edited(asked) { return edit(edited.input, kind, range: range, text: text, selected: selected) }
        guard asked != 0, asked == session, let (pane, shown) = typing else { return false }
        switch kind {
        case 1: pane.edit(.compose(text))
        case 2: if !shown.composed.isEmpty { pane.edit(.insert(shown.composed)) }
        case 4: pane.edit(.paste(text))
        case 0, 9: pane.edit(text.isEmpty ? .compose("") : .insert(text))
        default: break
        }
        return true
    }

    func scrollsPane(at p: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool {
        guard !scrolling, let pane = pane(at: p) else { return false }
        pane.scroll(at: pane.convert(p, from: nil), dx: dx, dy: dy, modifiers: modifiers)
        return true
    }

    func takesMouse(_ kind: UInt32, _ p: CGPoint, button: UInt32, clicks: UInt32 = 1, modifiers: UInt32 = 0) -> Bool {
        if kind == 1 || !window.isPressingText, paneTakesMouse(kind, p, button: button, clicks: clicks, modifiers: modifiers) { return true }
        guard kind < 3 else { return false }
        if kind == 1, window.focusTarget is PlacedPane { window.makeFirstResponder(nil) }
        let kinds: [LoomEventKind] = button == 1 ? [.primaryDragged, .secondaryDown, .secondaryUp] : [.moved, .primaryDown, .primaryUp]
        let event = Input(kinds[Int(kind)], in: window, at: p)
        (event.clickCount, event.eventModifiers) = (Int(clicks), Screen.flags(modifiers))
        return window.send(event)
    }

    func settlePress() {
        if window.isPressingText { _ = window.send(Input(.primaryUp, in: window, at: window.mouseLocationOutsideOfEventStream)) }
    }

    func takesScroll(_ p: CGPoint, dx: Double, dy: Double) -> Bool {
        let began = !scrolling
        scrolling = true
        cancelRest()
        if Screen.endsScrollAtRest { cancelRest = screen.clock.schedule(screen.scrollRouter.gestureTimeout) { [weak self] in _ = self?.endScroll(.ended) } }
        return send(began ? .began : .changed, p, dx: dx, dy: dy)
    }

    func endScroll(_ phase: LoomEventPhase) -> Bool {
        guard scrolling else { return false }
        scrolling = false
        cancelRest()
        let swiping = window.router.isSwiping
        _ = send(phase, window.mouseLocationOutsideOfEventStream, dx: 0, dy: 0)
        return swiping
    }

    private func send(_ phase: LoomEventPhase, _ p: CGPoint, dx: Double, dy: Double) -> Bool {
        let event = Input(.scroll, in: window, at: p)
        event.eventPhase = phase
        (event.scrollingDeltaX, event.scrollingDeltaY) = (CGFloat(dx), CGFloat(dy))
        return window.send(event)
    }

    fileprivate static func pinch(in window: LoomViewWindow?, at p: CGPoint, by magnification: Double, _ phase: Screen.Pinch, reached: @escaping (LoomHostView) -> Void) -> LoomInputEvent {
        let event = Input(.magnify, in: window, at: p)
        event.onReach = reached
        event.eventPhase = switch phase {
        case .began: .began
        case .changed: .changed
        case .ended: .ended
        case .cancelled: .cancelled
        }
        event.magnification = CGFloat(magnification)
        return event
    }
}
#else
final class DesktopStage {
    var screen: Screen? { nil }
    var embeddedScreens: [Screen] { [] }
    func holder(of _: String) -> Screen? { nil }
    func arrange(in _: CGSize, scale _: Double, time _: Double) {}
    func takesKey(_: String, modifiers _: UInt32) -> Bool { false }
    func takesMouse(_: UInt32, _: CGPoint, button _: UInt32, clicks _: UInt32 = 1, modifiers _: UInt32 = 0) -> Bool { false }
    func publishText(on _: Screen) -> Bool { false }
    func caret(_: UInt32, _: Range<Int>? = nil) -> CGRect? { nil }
    func takesText(_: UInt32, session _: UInt32, range _: Range<Int>? = nil, text _: String, selected _: Range<Int>? = nil) -> Bool { false }
    func index(_: UInt32, _: CGPoint) -> Int? { nil }
    func scrollsPane(at _: CGPoint, dx _: Double, dy _: Double, modifiers _: UInt32) -> Bool { false }
    func settlePress() {}
    var isTyping: Bool { false }
    var takesTyping: Bool { false }
    func yieldTyping(to _: Screen, selected _: String?) {}
    func takesScroll(_: CGPoint, dx _: Double, dy _: Double) -> Bool { false }
    func endScroll(_: LoomEventPhase) -> Bool { false }
}
#endif

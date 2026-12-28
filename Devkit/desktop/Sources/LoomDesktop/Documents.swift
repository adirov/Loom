#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI

final class Documents {
    private enum Kind { case page, card, popover }

    let window: LoomViewWindow
    let stage: DesktopStage
    let navigation: LoomNavigationHost
    private var pointer: DocumentPopover.Pointer?
    private var drawn = false
    private var scale = 1.0
    private var time = 0.0
    weak var returned: Element?
    private(set) var layers: [OpenedDocument] = [] { didSet { Desktop.layersChanged?() } }

    init(_ first: Screen, opens: ((String, [Value]) -> Bool)? = nil) throws {
        DesktopStage.install()
        DocumentPage.installBar()
        let kind = Self.kind(of: first), size = kind == .page ? first.initialSize : DocumentCard.windowSize(for: first)
        window = LoomViewWindow(size: size)
        let page = kind == .page ? DocumentPage(first, goesBack: false) : nil
        navigation = LoomNavigationHost(page?.host ?? LoomScreenHost(), window)
        if page == nil { navigation.controller.barHeight = 0 }
        navigation._frameRect = window.root.bounds
        navigation.view.autoresizingMask = [.width, .height]
        window.root.addSubview(navigation.view)
        navigation.viewDidAppear(false)
        stage = try DesktopStage(window, title: first.title)
        stage.asksFocusedViewFirst = false
        if let page {
            page.opens = opens
            add(page)
        } else {
            try open(first, as: kind, animated: false)
        }
    }

    private var corner: CGPoint { window.root.frame.origin }
    private func inside(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x - corner.x, y: p.y - corner.y) }

    var top: OpenedDocument? { layers.last }
    var reader: OpenedDocument? { layers.last(where: \.hasKeys) ?? layers.first }
    var menu: DocumentMenu? { Desktop.window(of: stage.screen).menu }
    var showsMenu: Bool { stage.screen.showsMenu || menu?.isShown == true }
    var popover: DocumentPopover? { layers.last as? DocumentPopover }

    private static func kind(of document: Screen) -> Kind {
        switch document.meta("presentation")?.asString {
        case "modal": .card
        case "popover": .popover
        default: .page
        }
    }

    func layer(of screen: Screen) -> OpenedDocument? { layers.first { $0.screens.contains { $0 === screen } } }

    private func add(_ layer: OpenedDocument) {
        giveKeyboard(to: layer)
        layers.append(layer)
        settle()
    }

    private func giveKeyboard(to layer: OpenedDocument) {
        for screen in layer.screens {
            screen.hasKeyboard = { [weak self, weak layer, weak screen] in
                guard let layer, self?.reader === layer else { return false }
                return screen === layer.screen || screen === (layer as? DocumentPage)?.shownView.screen
            }
        }
    }

    func followKeys() {
        guard let view = reader?.keyView, (window.focusTarget as? LoomViewInput)?.view !== view else { return }
        window.makeFirstResponder(view)
    }

    private func settle() {
        guard reader != nil else { return }
        for layer in layers { layer.document.acceptsFocus = layer.hasKeys }
        followKeys()
        window.title = (layers.last { $0 is DocumentPage } ?? layers.first)?.screen.title ?? ""
        loom_host_redraw()
    }

    private func open(_ next: Screen, as kind: Kind, at origin: (frame: CGRect?, anchor: DocumentPopover.Anchor?) = (nil, nil), animated: Bool, goesBack: Bool = true) throws {
        let moves = animated && !PressFades.areInstant
        switch kind {
        case .page:
            let page = DocumentPage(next, goesBack: goesBack)
            LoomView.setInterfaceRightToLeft(next.rightToLeft)
            navigation.push(page.host, moves && !next.reducesMotion)
            add(page)
        case .card:
            open(DocumentCard(next), animated: moves)
        case .popover:
            let popover = try DocumentPopover(next, at: origin.frame, anchor: origin.anchor)
            add(popover)
            popover.present(in: window, animated: moves)
            if let pointer, let point = pointer.point, origin.frame?.contains(point) == true { popover.track(pointer) }
        }
    }

    private func open(_ card: DocumentCard, animated: Bool) {
        add(card)
        if drawn { card.present(in: window, animated: animated, scale: scale, time: time) }
    }

    func ask(_ question: DocumentQuestion) {
        let covered = layers
        covered.forEach { $0.holdFocus() }
        covered.forEach { $0.release(except: question.screen) }
        open(question, animated: !PressFades.areInstant)
        cover(covered)
    }

    private func cover(_ covered: [OpenedDocument]) {
        menu?.close()
        for screen in [stage.screen] + covered.flatMap(\.screens) {
            screen.makeWay()
            screen.exit()
        }
    }

    func show(_ next: Screen, from opener: OpenedDocument, in document: Screen? = nil, asPage: Bool = true) throws {
        let kind = Self.kind(of: next), origin: (frame: CGRect?, anchor: DocumentPopover.Anchor?) = kind == .popover ? self.origin(in: opener, of: document ?? opener.screen) : (nil, nil)
        guard origin.anchor == nil || origin.frame != nil else { return }
        let kept = kind == .popover ? layers.firstIndex { $0 === opener } ?? 0 : 0
        if let replaced = layers.dropFirst(kept + 1).first(where: { ($0 as? DocumentPopover)?.closesItself == true }) { close(replaced, animated: kind != .popover) }
        if kind == .page { while let card = top, !(card is DocumentPage), close(card, animated: false) {} }
        let covered = layers
        if kind != .popover || next.meta("acceptsFocus")?.isTruthy == true {
            layers.forEach { $0.holdFocus() }
            layers.forEach { $0.release(except: next) }
        }
        try open(next, as: kind, at: origin, animated: asPage, goesBack: asPage)
        if layer(of: next)?.focusesOnOpen == true { next.wantFirstField() }
        cover(covered)
    }

    private func origin(in opener: OpenedDocument, of document: Screen) -> (frame: CGRect?, anchor: DocumentPopover.Anchor?) {
        let bar = (opener as? DocumentPage)?.barView?.screen
        for screen in [bar, document].compactMap({ $0 }) {
            guard let element = screen.hit(screen.menuPoint, Screen.interactive)?.element, screen !== bar || element.style.id.hasPrefix("navigation.") else { continue }
            return (screen.popoverAnchorFrame(for: element)?.offsetBy(dx: -corner.x, dy: -corner.y), DocumentPopover.Anchor(screen: screen, element: element))
        }
        let screen = document
        return (screen.menuPoint == .zero ? nil : CGRect(origin: inside(screen.placement.apply(screen.menuPoint)), size: .zero), nil)
    }

    @discardableResult
    func close(_ layer: OpenedDocument, animated: Bool = true) -> Bool {
        guard let first = layers.firstIndex(where: { $0 === layer }), first > 0 else { return false }
        let end = layers[(first + 1)...].firstIndex { !$0.isPopover } ?? layers.endIndex, closed = layers[first..<end]
        forget(Array(closed))
        if let page = layer as? DocumentPage {
            if navigation.controller === page.host, !navigation.isLocked { navigation.back(animated: animated && page.goesBack && !PressFades.areInstant && !page.screen.reducesMotion, checkHandler: false) } else { navigation.removeImmediately(page.host) }
        }
        for layer in closed { layer.leave(animated: animated && !PressFades.areInstant) }
        if let pointer { popover?.track(pointer) }
        return true
    }

    func removed(_ page: DocumentPage) {
        guard let first = layers.firstIndex(where: { $0 === page }), first > 0 else { return }
        let popovers = layers[(first + 1)...].prefix(while: \.isPopover)
        forget([page] + popovers)
        for popover in popovers { popover.leave(animated: true) }
    }

    private func makeWay() {
        while let question = top as? DocumentQuestion, close(question, animated: false) {}
        menu?.close()
        for screen in [stage.screen] + layers.flatMap(\.screens) { screen.makeWay() }
    }

    private func forget(_ closed: [OpenedDocument]) {
        layers.removeAll { layer in closed.contains { $0 === layer } }
        menu?.close()
        stage.screen.makeWay()
        for layer in closed.reversed() {
            for screen in layer.screens { screen.makeWay() }
            layer.stop()
            for screen in layer.screens { stage.screen.flights?.end(in: screen) }
        }
        settle()
        returnFocus()
    }

    func replace(_ old: Screen, with next: Screen) {
        guard let layer = layer(of: old) else { return }
        if old.wearsOpenerTheme, let index = layers.firstIndex(where: { $0 === layer }) {
            if index > 0 { next.takeTheme(of: layers[index - 1].screen) } else { next.keepOpenerTheme(of: old) }
        }
        guard !next.shows(old) else { return }
        old.reportSteps()
        makeWay()
        next.continues(old)
        layer.replace(with: next)
        giveKeyboard(to: layer)
        for case let popover as DocumentPopover in layers { popover.moveAnchor(from: old, to: next) }
        settle()
    }

    func end() {
        menu?.close()
        for layer in layers.reversed() {
            for screen in layer.screens { screen.makeWay() }
            layer.stop()
            (layer as? DocumentPage)?.end()
        }
        layers = []
    }

    func arrange(in size: CGSize, scale: Double, time: Double) {
        (self.scale, self.time) = (scale, time)
        if !navigation.isLocked, let page = layers.last(where: { $0 is DocumentPage }) { LoomView.setInterfaceRightToLeft(page.screen.rightToLeft) }
        stage.follow(size)
        let size = window.root.bounds.size
        if !drawn { for case let card as DocumentCard in layers { card.present(in: window, animated: false, scale: scale, time: time) } }
        drawn = true
        while let popover, popover.hasResized(to: size) || (!popover.followsAnchor && popover.pointerLeft(at: time)), close(popover) {}
        if showsMenu { DocumentPopover.dropLeaving(in: window.root) }
        for layer in layers { layer.arrange(in: size, scale: scale, time: time) }
    }

    func followAnchors(at time: Double) {
        let size = window.root.bounds.size
        for case let popover as DocumentPopover in layers where popover.followsAnchor && layers.contains(where: { $0 === popover }) {
            if !popover.followAnchor(in: size, tracksPointer: popover === self.popover) { close(popover, animated: false) }
        }
        while let popover, popover.followsAnchor, popover.pointerLeft(at: time), close(popover) {}
    }

    func track(at point: CGPoint?, held: Bool) {
        let pointer = DocumentPopover.Pointer(point: point.map(inside), held: held)
        self.pointer = pointer
        popover?.track(pointer)
    }

    func leavePopovers(at point: CGPoint) {
        let p = inside(point)
        while let popover, !showsMenu, !popover.frame.contains(p), close(popover) {}
    }

    func takesEscape(_ modifiers: UInt32) -> Bool {
        guard let popover, !stage.screen.keepsShortcuts else { return false }
        return popover.screen.takes("escape", modifiers: modifiers) || close(popover)
    }

    func contentTakesEscape() -> Bool { !stage.isTyping && !stage.screen.editing && stage.screen.takes("escape", modifiers: 0) }

    func takesTab(_ modifiers: UInt32) -> Bool {
        guard modifiers & 30 == 0, let page = top as? DocumentPage, let sections = page.sections, !stage.screen.keepsShortcuts else { return false }
        return sections.selectNext()
    }

    func holder(of id: String) -> Screen? {
        for layer in layers.reversed() where !layer.isPopover || layer.screen.hasElement(id) {
            let page = layer as? DocumentPage
            return [layer.screen, page?.shownView.screen, page?.barView?.screen, page?.keyView.screen, layer.chrome?.screen].compactMap { $0 }.first { $0.hasElement(id) } ?? layer.screen
        }
        return nil
    }

    func takes(_ name: String, _ arguments: [Value], from layer: OpenedDocument, in document: Screen) -> Bool {
        return Desktop.window(of: document).perform {
            switch name {
            case "open": return Self.open(arguments, from: document) { try show($0, from: layer, in: document) }
            case "openWindow": return Self.open(arguments, from: document) { _ = try Desktop.openWindow($0) }
            case "fullScreen": return Desktop.fullScreen(arguments, from: document)
            case "close": return close(layer) || Desktop.closeWindow(of: self)
            case "dragFiles": return document.runtime.trust >= .app && Desktop.dragFiles(FileDrag.paths(arguments), from: document)
            case "launchFlight": return document.launchFlight(arguments)
            default: return false
            }
        }
    }

    private static func open(_ args: [Value], from opener: Screen, showing: (Screen) throws -> Void) -> Bool {
        guard let name = args.first?.asString else { return false }
        do { try showing(sibling(name, state: args.count > 1 ? args[1].fields ?? [:] : [:], of: opener)) } catch { Log.warn("\(error)") }
        return true
    }

    static func sibling(_ name: String, state: [String: Value], of opener: Screen) throws -> Screen {
        guard let options = try opener.options?.sibling(name) else { throw Failure("cannot open \(name): its folder has no such document") }
        let next = try Screen(options, state: state), needs = next.unmetNeeds
        guard needs.isEmpty else { throw Failure("\(name) needs \(needs.joined(separator: ", "))") }
        next.takeTheme(of: opener)
        return next
    }
}

extension Desktop {
    fileprivate static func closeWindow(of documents: Documents) -> Bool {
        guard window !== main, window.documents === documents else { return false }
        window.close()
        return true
    }
}
#endif

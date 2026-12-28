#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI

class DocumentCard: OpenedDocument, LoomDocumentModalContent {
    private static let inset: CGFloat = 46
    private static let header: CGFloat = 56
    private static let footer: CGFloat = 60
    private static let margin: CGFloat = 12
    private static let lift: CGFloat = 100
    private static let chrome = Result { try LoomCompiler.compile(source) }
    private static let source = #"""
    meta background = "clear"
    state card = nil
    state requested = nil
    state bw = 0
    state bh = 0
    state moves = nil
    state fade = []
    state run = 0
    state dimAlpha = 0.6
    state dimmed = 1
    state lift = 0

    func fades() = ["done": "chrome"]
    on present(steps, layer) { if count(steps) > 0 { fade = [0, 1]; run = run + 1; moves = fades() } }
    on rise() { withAnimation(0.2) { lift = 0 } }
    on dismiss(kind, layer) { fade = [1, 0]; run = run + 1; moves = fades() }
    on handOver(closing, alpha, seconds) { withAnimation(0.2) { dimmed = closing ? 1 : 0 } }

    ZStack(alignment: .topLeading) {
        Rect().fill("#000000").opacity(dimAlpha * dimmed).fillWidth().fillHeight().pressOpacity(1).accessibility(role: "none").onTap { emit("close") }.id("dim")
        if card != nil {
            ZStack(alignment: .topLeading) {
                Rect().fill("clear").fillWidth().fillHeight().accessibility(role: "none").onTap {}.id("modal.page")
                if card.header {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("clear").fillWidth().fillHeight().accessibility(role: "none").onTap {}
                        if card.edge { Rect().gradient(colors: [card.surface, card.fade], stops: [0.82, 1], angle: 90).fillWidth().fillHeight() }
                        VStack(spacing: 0, alignment: .center) {
                            Text(card.title).font(size: 14, weight: .medium).color(.text).lineLimit(2).textAlign(.center)
                        }.justify(.center).padding(h: 56).fillWidth().fillHeight()
                        if card.closes {
                            ZStack(alignment: .center) {
                                Path("M0 0L11 11M11 0L0 11").frame(width: 11, height: 11).border(.grayIcon, width: 1.6).lineCap("round")
                            }.frame(width: 36, height: 36).cornerRadius(18).hoverColor(.highlight).accessibility("Close").onTap { emit("close") }.margin(leading: 10, top: 10)
                        }
                    }.fillWidth().frame(height: 56).aboveNatives()
                }
                Media("modal:content").fillWidth().frame(height: card.room).margin(top: card.top).id("modal.content")
                if card.button != nil {
                    Button(card.button) { emit("primary") }.fontSize(14).frame(width: card.width - 40, height: 40).cornerRadius(20)
                        .background(card.destructive ? "red" : "accent").disabled(!card.enabled).margin(leading: 20, top: card.height - 60)
                }
            }.frame(width: card.width, height: card.height).background(card.surface).cornerRadius(20).clip()
                .shadow(color: .black, radius: 14, y: 0, opacity: 0.24).margin(leading: card.x, top: card.y).offset(y: lift).id("modal.container")
        }
        Spacer().frame(width: 0, height: 0).keyframes(opacity: fade, duration: 0.2, curve: "easeOut", restart: run).accessibility(role: "none").id("modal.motion.chrome")
    }.frame(width: bw, height: bh)
    """#

    private(set) var frame = CGRect.zero
    private var look: [String: Value] = [:]
    private var modal: LoomDocumentModal?
    private var rise = 0 { didSet { room.comingSlide = rise > 0 ? CGPoint(x: 0, y: Self.lift) : nil } }
    var edges: CGFloat { 130 }
    override var chrome: LoomView? { modal?.rootView.loomView }

    override func replace(with next: Screen) {
        super.replace(with: next)
        document.autoresizingMask = [.width, .height]
    }

    static func width(_ content: Screen) -> CGFloat { max(280, length("width", content) ?? 340) }

    static func windowSize(for content: Screen) -> CGSize {
        let usual = content.initialSize
        return content.options?.size ?? CGSize(width: max(usual.width, width(content) + 80), height: max(usual.height, 700))
    }

    func present(in window: LoomViewWindow, animated: Bool, scale: Double, time: Double) {
        modalFrame = window.root.bounds
        rise = animated && !screen.reducesMotion ? 2 : 0
        _ = follow(in: window.root.bounds.size, scale: scale, time: time)
        let modal = LoomDocumentModal(content: self, window: window, animated: animated, appear: screen.reducesMotion ? .alpha : .bottomToCenter)
        self.modal = modal
        for view in [modal.rootView.contentView, room] { view.autoresizesSubviews = true }
        (room.masksToBounds, room.cornerRadius) = (true, modalCornerRadius)
        for view in [room, document] { (view.frame, view.autoresizingMask) = (modal.rootView.contentView.bounds, [.width, .height]) }
        modal.show()
        modal.rootView.refreshContent()
    }

    override func arrange(in size: CGSize, scale: Double, time: Double) {
        if rise > 0 {
            rise -= 1
            if rise == 0 { modal?.rootView.play("rise", [], onto: [:]) }
        }
        if let chrome = chrome?.screen, chrome.themeIdentity != screen.themeIdentity { chrome.takeTheme(of: screen) }
        guard follow(in: size, scale: scale, time: time) else { return }
        modal?.rootView.set(["card": .record(look)])
    }

    override func leave(animated: Bool) {
        modal?.rootView.userInteractionEnabled = false
        modal?.rootView.view.isHidden = !animated
        modal?.dismiss(animated ? .common : .noneDelayed(duration: 0))
    }

    private func follow(in size: CGSize, scale: Double, time: Double) -> Bool {
        let title = screen.document.title, closes = screen.meta("closeButton")?.isTruthy == true, button = screen.meta("button")?.asString
        let hasHeader = screen.meta("header")?.isTruthy ?? (!title.isEmpty || closes), edged = screen.meta("headerEdge")?.isTruthy != false
        let footer = button == nil ? 0 : Self.footer, width = max(1, min(Self.width(screen), size.width - 2 * Self.margin))
        let limit = min(900, max(100, size.height - edges - footer))
        let natural = screen.measure(width: width, limit: limit, inset: hasHeader ? Self.inset : 0, scale: scale, time: time)
        let top = hasHeader && natural.list == nil ? Self.header : 0
        let height = min(limit, natural.list == nil ? Self.length("height", screen) ?? natural.height + top : natural.height) + footer
        frame = ModalContainerLayout.centered(CGSize(width: width, height: min(height.rounded(.up), size.height)), in: size)
        let edge = edged && (natural.list.map { $0.scrollOffset.y > 0 } == true || screen.meta("headerActive")?.isTruthy == true)
        func number(_ value: CGFloat) -> Value { .double(Double(value)) }
        var look: [String: Value] = [
            "x": number(screen.rightToLeft ? size.width - frame.maxX : frame.minX), "y": number(frame.minY), "width": number(frame.width), "height": number(frame.height),
            "header": .bool(hasHeader && (!title.isEmpty || closes || edge)), "title": .string(screen.localized(title)), "closes": .bool(closes), "edge": .bool(edge), "top": number(top),
            "room": number(max(0, frame.height - top - footer)), "surface": Self.hex(screen.background), "fade": Self.hex(screen.background.opaque(0)),
        ]
        if let button {
            func slot(_ name: String) -> Value? { screen.meta(name)?.asString.flatMap { screen.runtime.value(of: $0) } }
            let state = slot("buttonState")?.fields ?? [:]
            look["button"] = .string(screen.localized(state["title"]?.asString ?? button))
            look["enabled"] = .bool((slot("buttonEnabled") ?? state["enabled"])?.isTruthy ?? true)
            look["destructive"] = .bool(state["destructive"]?.isTruthy ?? (screen.meta("buttonStyle")?.asString == "destructive"))
        }
        var corners: CACornerMask = []
        if top == 0 { corners.formUnion([.layerMinXMinYCorner, .layerMaxXMinYCorner]) }
        if button == nil { corners.formUnion([.layerMinXMaxYCorner, .layerMaxXMaxYCorner]) }
        room.maskedCorners = corners
        defer { self.look = look }
        return look != self.look
    }

    var view: LoomPlatformView { room }
    var modalFrame = CGRect.zero
    var modalSize: CGSize { frame.size }
    var modalTraits: LoomDocumentModal.Traits {
        var traits = LoomDocumentModal.Traits()
        (traits.handlesAllEvents, traits.accepts) = (false, true)
        return traits
    }
    var modalCornerRadius: CGFloat { 20 }
    var modalBackgroundColor: LoomColor? { .ink(screen.background) }

    func modalChrome(bounds: CGSize) -> LoomDocumentModal.Chrome {
        .init(document: (try? Self.chrome.get()) ?? screen.document, state: ["card": .record(look), "lift": .double(rise > 0 ? Double(Self.lift) : 0), "requested": LoomDocumentModal.requested(frame.size), "bw": .double(Double(bounds.width)), "bh": .double(Double(bounds.height))],
              context: document.context)
    }

    func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult? {
        switch action {
        case "askEscape" where screen.editing || Desktop.window(of: screen).documents?.showsMenu == true: return .rejected
        case "askEscape" where Desktop.window(of: screen).documents?.contentTakesEscape() == true: return .invoked
        case "close", "askEscape", "background": return Desktop.window(of: screen).documents?.close(self) == true ? .invoked : nil
        case "askReturn": return takesReturn() ? .invoked : nil
        case "primary": return screen.send("primary") ? .invoked : nil
        default: return nil
        }
    }

    func modalAttach(_ modal: LoomDocumentModal?, window: LoomHostWindow) { if modal == nil { self.modal = nil } }
    func modalLoad() {}
    func modalWhenReady(_ ready: @escaping () -> Void) -> () -> Void { ready(); return {} }
    func modalWillAppear() {}
    func modalDidAppear(_ animated: Bool) {}
    func modalWillDisappear() {}
    func modalDidDisappear() {}
    func modalMeasure(_ size: CGSize) {}
    func modalLayout(_ frame: CGRect, duration: Double?, curve: String) {}
    func modalDidResize(_ size: CGSize, animated: Bool) {}
    func modalFirstResponder() -> LoomFocusTarget? {
        guard let input = document.window?.focusTarget as? LoomViewInput, input.view?.isDescendant(of: document) == true else { return document }
        return input
    }
}
#endif

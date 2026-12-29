import CLoomHost
import Foundation
import LoomCore

public struct DraggedContent: Equatable {
    public struct Picture: Equatable {
        public let type: String
        public let data: Data

        public init?(mimeType: String, data: Data) {
            guard let type = Self.types[mimeType] else { return nil }
            (self.type, self.data) = (type, data)
        }

        static let types = ["image/png": "public.png", "image/tiff": "public.tiff", "image/jpeg": "public.jpeg", "image/webp": "org.webmproject.webp",
                            "image/gif": "com.compuserve.gif", "image/bmp": "com.microsoft.bmp"]
        public static let unread = Picture(mimeType: "image/png", data: Data())
    }

    public var text: String?
    public var picture: Picture?

    public init(text: String? = nil, picture: Picture? = nil) { (self.text, self.picture) = (text, picture) }
}

extension Screen {
    public var files: [String] {
        get { drops.contents.files }
        set { drops.contents = LoomDropContents(kinds: DropKinds.files, files: newValue, board: Self.dragBoard?.name ?? "") }
    }
    public static var dragBoard: (name: String, write: ([String], DraggedContent?) -> Void)?
    private static weak var boardOwner: Screen?
    private static var boardFiles: [String] = []

    private static func isPlainText(_ contents: LoomDropContents) -> Bool {
        contents.kinds == DropKinds.text && contents.files.isEmpty
    }

    private func shieldsDrops(at p: CGPoint, contents: LoomDropContents) -> Bool {
        guard runtime.dropTargets, document.uses(.aboveNatives) else { return false }
        var plan = LoomDropShieldPlan()
        func gather(_ e: Element) {
            if painter.look(e).hidden { return }
            if e.style.aboveNatives, LoomDropShieldPlan.covers(e, isShown: hostRaises(e)) { plan.cover(window(e).bounds(CGRect(origin: .zero, size: e.frame.size)), kinds: e.style.dropKinds) }
            for child in e.children where e.hostsChosenAlternative(child) { gather(child) }
        }
        gather(runtime.root)
        return plan.kinds & contents.kinds != 0 && plan.area(in: CGRect(origin: .zero, size: size))?.contains(p) == true
    }

    private func raisedShield(at p: CGPoint, contents: LoomDropContents) -> Screen? {
        guard !raised.isEmpty else { return nil }
        var found: Screen?
        _ = hit(p) { e in
            guard e.kind == .media, let layer = raised[Painter.source(e)], layer.presented == nil,
                  layer.screen.shieldsDrops(at: layer.screen.local(p), contents: contents) else { return false }
            found = layer.screen
            return true
        }
        return found
    }

    private func acceptsFieldText(at p: CGPoint, contents: LoomDropContents) -> Bool {
        guard Self.isPlainText(contents), isReached?(p) != false, let (e, _) = fieldDrop(at: p) else { return false }
        return !LoomDropTargets.accepts(e, kinds: contents.kinds)
    }

    private func takesDrop(_ e: Element) -> Bool {
        Field.takes(e) && !Field.takesKeys(e) && !Field.secret(e) && !e.style.disabled && (!e.style.declinesFocus || painter.field?.element === e)
    }

    func fieldDrop(at p: CGPoint) -> (Element, CGPoint)? {
        guard let (e, local) = hit(p, Self.interactive), takesDrop(e), !clears(e, at: local) else { return nil }
        return (e, local)
    }

    private func aimExternalField(at p: CGPoint?, scrolls: Bool = true) -> Bool {
        let old = painter.fieldDrop?.field
        clearExternalFieldDrop()
        guard let p, let found = aimFieldDrop(at: p, keeping: old, scrolls: scrolls, rescan: { [weak self] in
            guard let self, self.painter.fieldDrop != nil else { return }
            _ = self.aimExternalField(at: p)
            loom_host_redraw()
        }) else { return false }
        (painter.fieldDrop, cancelFieldDropScroll) = found
        return true
    }

    private func clearExternalFieldDrop() {
        cancelFieldDropScroll()
        cancelFieldDropScroll = {}
        painter.fieldDrop = nil
    }

    private func takesDrops(at p: CGPoint, contents: LoomDropContents) -> Bool {
        acceptsFieldText(at: p, contents: contents) ||
            (passesThroughNonInteractive ? hit(p, { LoomDropTargets.accepts($0, kinds: contents.kinds) }) != nil : runtime.dropTargets) ||
            dropChild(at: p, contents: contents) != nil
    }

    private func dropChild(at p: CGPoint, contents: LoomDropContents) -> Screen? {
        guard !nested.isEmpty, !shieldsDrops(at: p, contents: contents) else { return nil }
        var found: Screen?
        _ = hit(p) { e in
            guard e.kind == .media else { return false }
            let id = Painter.source(e)
            found = raised[id].flatMap { $0.presented == nil && $0.screen.shieldsDrops(at: $0.screen.local(p), contents: contents) ? $0.screen : nil }
                ?? nested[id].flatMap { $0.takesDrops(at: $0.local(p), contents: contents) ? $0 : nil }
            return found != nil
        }
        return found
    }

    private func fillBoard() {
        guard parent == nil, Self.boardOwner !== self || Self.boardFiles != files else { return }
        (Self.boardOwner, Self.boardFiles) = (self, files)
        Self.dragBoard?.write(files, nil)
    }

    public func carry(_ content: DraggedContent) {
        drops.contents = LoomDropContents(files: [], hasImage: content.picture != nil, text: content.text, board: Self.dragBoard?.name ?? "")
        (Self.boardOwner, Self.boardFiles) = (self, [])
        Self.dragBoard?.write([], content)
    }

    public func letGoOfFiles() {
        _ = dropInput?(nil, nil)
        clearExternalFieldDrop()
        files = []
        guard Self.boardOwner === self else { return }
        Self.boardFiles = []
        Self.dragBoard?.write([], nil)
        Self.boardOwner = nil
    }

#if LOOM_PORTABLE && !os(Android)
    private func leaveRustDrop() {
        if let contents = rustDropContents, let page = rustDropPage {
            _ = page.drop(contents, phase: "leave", at: .zero)
        }
        (rustDropPage, rustDropContents) = (nil, nil)
    }

    /// Portable Rust pages receive drops before the Swift document routing,
    /// matching the native host's pageDrop precedence.
    private func routeRustDrop(_ contents: LoomDropContents, at point: CGPoint?, phase: String) -> Bool? {
        guard drawsRustPage, let page = hostedPage, page.takesDrops() else {
            leaveRustDrop()
            return nil
        }
        guard let point else {
            leaveRustDrop()
            return nil
        }
        if rustDropPage !== page || rustDropContents != contents { leaveRustDrop() }
        rustDropPage = page
        rustDropContents = contents
        return page.drop(contents, phase: phase, at: point)
    }
#endif

    public func dragFiles(to p: CGPoint?) {
        if p != nil { fillBoard() }
        let contents = drops.contents
        let shielded = p.map { shieldsDrops(at: $0, contents: contents) || raisedShield(at: $0, contents: contents) != nil } ?? false
#if LOOM_PORTABLE && !os(Android)
        if shielded { leaveRustDrop() }
        if !shielded, let handled = routeRustDrop(contents, at: p, phase: "over") {
            if p == nil { letGoOfFiles() }
            _ = handled
            loom_host_redraw()
            return
        }
#endif
        let takesEditor = !shielded && Self.isPlainText(contents) && (p.map { dropInput?($0, nil) == true } ?? false)
        if !takesEditor { _ = dropInput?(nil, nil) }
        let under = takesEditor ? nil : p.flatMap { dropChild(at: $0, contents: contents) }
        if draggedChild !== under { draggedChild?.dragFiles(to: nil) }
        draggedChild = under
        if let under, let p {
            under.drops.contents = contents
            under.dragFiles(to: under.local(p))
        }
        let takesField = !takesEditor && under == nil && !shielded && (p.map { acceptsFieldText(at: $0, contents: contents) && aimExternalField(at: $0) } ?? false)
        if !takesField { clearExternalFieldDrop() }
        if let p, !takesEditor, !takesField {
            _ = drops.hover(in: runtime, over: { hit(p, drops.accepts)?.element }, relayout: layoutChanges)
        } else { drops.move(over: nil, in: runtime) }
        if p == nil { letGoOfFiles() }
        loom_host_redraw()
    }

    @discardableResult
    public func dropFiles(at p: CGPoint) -> Bool {
        dragFiles(to: p)
        let contents = drops.contents
        let shielded = shieldsDrops(at: p, contents: contents) || raisedShield(at: p, contents: contents) != nil
#if LOOM_PORTABLE && !os(Android)
        if !shielded, let handled = routeRustDrop(contents, at: p, phase: "land") {
            leaveRustDrop()
            if handled { loom_host_redraw() }
            return handled
        }
#endif
        var dropped = false
        if !shielded, Self.isPlainText(contents), dropInput?(p, contents.text) == true {
            dropped = true
        } else if let under = draggedChild {
            dropped = under.dropFiles(at: under.local(p))
        } else if !shielded, acceptsFieldText(at: p, contents: contents), aimExternalField(at: p, scrolls: false), let target = painter.fieldDrop {
            clearExternalFieldDrop()
            dropped = dropText(contents.text, into: target)
        }
        if !dropped { dropped = drops.drop(on: hit(p, drops.lands)?.element, in: runtime) }
        dragFiles(to: nil)
        return dropped
    }
}

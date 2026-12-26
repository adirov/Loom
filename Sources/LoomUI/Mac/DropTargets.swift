import AppKit
import LoomCore

extension LoomDropContents {
    init(_ board: NSPasteboard) {
        let types = Set(board.types ?? [])
        var files: [String] = []
        if types.contains(.fileURL), let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] {
            files = urls.map { $0.path }
        }
        if files.isEmpty, types.contains(LoomDropContents.filenames), let list = board.propertyList(forType: LoomDropContents.filenames) as? [String] {
            files = list
        }
        self.init(files: files, hasImage: types.contains(.tiff) || types.contains(.png),
                  text: types.contains(.string) ? board.string(forType: .string) ?? "" : nil, board: board.name.rawValue)
    }

    static let filenames = NSPasteboard.PasteboardType("NSFilenamesPboardType")
    static let types: [NSPasteboard.PasteboardType] = [.fileURL, filenames, .tiff, .png, .string]

    static func types(_ kinds: UInt8) -> [NSPasteboard.PasteboardType] {
        var types: [NSPasteboard.PasteboardType] = []
        if kinds & DropKinds.files != 0 { types += [.fileURL, filenames] }
        if kinds & DropKinds.image != 0 { types += [.tiff, .png] }
        if kinds & DropKinds.text != 0 { types.append(.string) }
        return types
    }
}

public protocol LoomHostDropTarget: AnyObject {
    var dropTypes: [NSPasteboard.PasteboardType] { get }
    func update(_ sender: NSDraggingInfo) -> NSDragOperation
    func perform(_ sender: NSDraggingInfo) -> Bool
    func exit()
}

final class LoomDropShieldView: NSView {
    weak var owner: LoomView?
    var kinds: UInt8 = 0

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { owner?.draggingEntered(sender) ?? [] }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { owner?.draggingUpdated(sender) ?? [] }
    override func draggingExited(_ sender: NSDraggingInfo?) { owner?.draggingExited(sender) }
    override func draggingEnded(_ sender: NSDraggingInfo) { owner?.draggingEnded(sender) }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { owner?.prepareForDragOperation(sender) ?? false }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool { owner?.performDragOperation(sender) ?? false }
}

extension LoomView {
    func hostDropTarget(for board: NSPasteboard) -> LoomHostDropTarget? {
        guard let hostDrop, board.availableType(from: hostDrop.dropTypes) != nil else { return nil }
        return hostDrop
    }

    func syncDropShield() {
        var plan = LoomDropShieldPlan()
        for anchor in renderer.raised.values {
            guard let e = anchor.element, LoomDropShieldPlan.covers(e, isShown: e.rendered) else { continue }
            plan.cover(rect(of: e), kinds: e.style.dropKinds)
        }
        guard let area = plan.area(in: bounds) else {
            if let shield = dropShield {
                dropShield = nil
                shield.unregisterDraggedTypes()
                shield.removeFromSuperview()
            }
            return
        }
        let shield: LoomDropShieldView
        if let existing = dropShield {
            shield = existing
        } else {
            shield = LoomDropShieldView(frame: area)
            shield.owner = self
            dropShield = shield
        }
        if shield.kinds != plan.kinds {
            shield.kinds = plan.kinds
            shield.unregisterDraggedTypes()
            shield.registerForDraggedTypes(LoomDropContents.types(plan.kinds))
        }
        if shield.frame != area { shield.frame = area }
        if shield.superview !== self || subviews.last !== shield { addSubview(shield, positioned: .above, relativeTo: nil) }
    }

    func registerDropTypesIfNeeded() {
        guard runtime.dropTargets, !dropRegistered else { return }
        dropRegistered = true
        registerForDraggedTypes(LoomDropContents.types)
    }

    public override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { dropEntered(sender) }
    public override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { dropMoved(sender) }
    public override func draggingExited(_ sender: NSDraggingInfo?) { dropEnded() }
    public override func draggingEnded(_ sender: NSDraggingInfo) { dropEnded() }
    public override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { dropPrepared(sender) }
    public override func performDragOperation(_ sender: NSDraggingInfo) -> Bool { dropPerformed(sender) }
}

extension LoomView: LoomDropReceiver {
    static var dropCopy: NSDragOperation { .copy }
    var hasDropInput: Bool { documentTextInput != nil }

    private func point(of drag: NSDraggingInfo) -> CGPoint { convert(drag.draggingLocation, from: nil) }

    func dropContents(_ drag: NSDraggingInfo) -> LoomDropContents { LoomDropContents(drag.draggingPasteboard) }
    func dropElement(under drag: NSDraggingInfo, where accepts: (Element) -> Bool) -> Element? { hit(runtime.root, point(of: drag), accepts)?.0 }
    func hostDropOperation(_ drag: NSDraggingInfo) -> NSDragOperation? { hostDropTarget(for: drag.draggingPasteboard)?.update(drag) }
    func performHostDrop(_ drag: NSDraggingInfo) -> Bool? { hostDropTarget(for: drag.draggingPasteboard)?.perform(drag) }
    func inputDropOperation(_ drag: NSDraggingInfo) -> NSDragOperation? { documentTextInput?.dragOperation(drag, at: point(of: drag)) }
    func performInputDrop(_ drag: NSDraggingInfo) -> Bool? { documentTextInput?.performDrop(drag, at: point(of: drag)) }
    func endHostDrop() { hostDrop?.exit() }
    func endInputDrop() { documentTextInput?.endDrag() }
    func relayoutDrop() { updateNow() }
}

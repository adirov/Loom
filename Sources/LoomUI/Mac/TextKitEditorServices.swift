import AppKit

extension LoomTextKitEditor {
    static let serviceTypes: [NSPasteboard.PasteboardType] = [.rtf, .string]

    static func registerServiceTypes() {
        NSApp?.registerServicesMenuSendTypes(serviceTypes, returnTypes: serviceTypes)
    }

    public func acceptsService(sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Bool {
        acceptsTextServices && LoomTextService.isAccepted(sends: sendType.map(Self.serviceTypes.contains), returns: returnType.map(Self.serviceTypes.contains),
                                                          hasSelection: selection.length > 0, isEditable: isEditable)
    }

    public func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let range = selection
        guard range.length > 0 else { return false }
        let text = exportedText(in: range)
        let wanted = Self.serviceTypes.filter(types.contains)
        guard !wanted.isEmpty else { return false }
        pasteboard.declareTypes(wanted, owner: nil)
        var wrote = false
        for type in wanted {
            switch type {
            case .rtf:
                if let data = text.rtf(from: NSRange(location: 0, length: text.length), documentAttributes: [:]) {
                    wrote = pasteboard.setData(data, forType: .rtf) || wrote
                }
            default:
                wrote = pasteboard.setString(text.string, forType: .string) || wrote
            }
        }
        return wrote
    }

    public func readSelection(from pasteboard: NSPasteboard) -> Bool {
        guard isEditable else { return false }
        if let pasteboardHandler, pasteboardHandler(pasteboard) { return true }
        guard let text = readText(from: pasteboard, rich: allowsRichPaste) else { return false }
        unmark()
        return edit(.other, replacing: selection, with: text, checks: true)
    }
}

extension LoomTextKitEditor: NSDraggingSource {
    public func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        let offer = LoomTextDrop.offer(withinApplication: context == .withinApplication, isEditable: isEditable)
        var operations: NSDragOperation = []
        if offer.copy { operations.insert(.copy) }
        if offer.move { operations.insert(.move) }
        if offer.delete { operations.insert(.delete) }
        return operations
    }

    public func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        finishTextDrag(operation: operation)
    }

    func finishTextDrag(operation: NSDragOperation) {
        finishTextDrag(movedAway: operation.contains(.move) || operation.contains(.delete))
    }
}

extension LoomTextKitEditor {
    public var draggedTypes: [NSPasteboard.PasteboardType] {
        isEditable ? [.rtf, .string] : []
    }

    public func dragOperation(_ info: NSDraggingInfo, at point: NSPoint) -> NSDragOperation? {
        dropOperation(pasteboard: info.draggingPasteboard, at: point, fromSelf: (info.draggingSource as AnyObject?) === self,
                      allowed: info.draggingSourceOperationMask)
    }

    public func performDrop(_ info: NSDraggingInfo, at point: NSPoint) -> Bool? {
        performDrop(pasteboard: info.draggingPasteboard, at: point, fromSelf: (info.draggingSource as AnyObject?) === self,
                    allowed: info.draggingSourceOperationMask)
    }

    public func dropOperation(pasteboard: NSPasteboard, at point: NSPoint, fromSelf: Bool, allowed: NSDragOperation) -> NSDragOperation? {
        dropAction(pasteboard: pasteboard, at: point, fromSelf: fromSelf, allowed: allowed).map { action in
            switch action {
            case .none: return []
            case .copy: return .copy
            case .move: return .move
            case .generic: return .generic
            }
        }
    }

    private func dropAction(pasteboard: NSPasteboard, at point: NSPoint, fromSelf: Bool, allowed: NSDragOperation) -> LoomTextDropAction? {
        guard isEditable, pasteboard.availableType(from: [.rtf, .string]) != nil else { return nil }
        let offer = LoomTextDropOffer(copy: allowed.contains(.copy), move: allowed.contains(.move), generic: allowed.contains(.generic))
        return dropAction(at: point, offer: offer, fromSelf: fromSelf)
    }

    public func performDrop(pasteboard: NSPasteboard, at point: NSPoint, fromSelf: Bool, allowed: NSDragOperation) -> Bool? {
        dropAction(pasteboard: pasteboard, at: point, fromSelf: fromSelf, allowed: allowed).map { action in
            drop(action, at: point) { readText(from: pasteboard, rich: allowsRichPaste) }
        }
    }
}

public final class LoomTextInlineAttachment: NSTextAttachment {
    public let identifier: String
    public let size: CGSize
    public let baselineOffset: CGFloat
    public let text: String
    public let payload: Any?

    public init(identifier: String, size: CGSize, baselineOffset: CGFloat = 0, text: String, payload: Any? = nil) {
        self.identifier = identifier
        self.size = size
        self.baselineOffset = baselineOffset
        self.text = text
        self.payload = payload
        super.init(data: nil, ofType: nil)
        bounds = box.bounds
        attachmentCell = LoomInlineAttachmentCell(box)
    }

    var box: InlineAttachmentBox { InlineAttachmentBox(size: size, baselineOffset: baselineOffset) }

    public required init?(coder: NSCoder) {
        return nil
    }

    public override func attachmentBounds(for textContainer: NSTextContainer?, proposedLineFragment lineFrag: CGRect, glyphPosition position: CGPoint, characterIndex charIndex: Int) -> CGRect {
        box.bounds
    }

    public override func image(forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int) -> NSImage? {
        nil
    }
}

final class LoomInlineAttachmentCell: NSTextAttachmentCell {
    private let box: InlineAttachmentBox

    init(_ box: InlineAttachmentBox) {
        self.box = box
        super.init(imageCell: nil)
    }

    required init(coder: NSCoder) {
        box = InlineAttachmentBox(size: .zero, baselineOffset: 0)
        super.init(coder: coder)
    }

    override func cellSize() -> NSSize { box.size }
    override func cellBaselineOffset() -> NSPoint { box.baseline }
}

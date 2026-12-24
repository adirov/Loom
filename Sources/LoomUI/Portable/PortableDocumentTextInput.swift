#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomDocumentTextInput: AnyObject {
    var string: String { get }
    var selection: NSRange { get }
    var markedRange: NSRange { get }
    func insert(_ text: String, replacing range: NSRange)
    func mark(_ text: String, selecting selection: NSRange, replacing range: NSRange)
    func unmark()
    func paste(_ text: String)
    func select(_ range: NSRange)
    func rect(for proposedRange: NSRange) -> (rect: CGRect, range: NSRange)?
    func index(at point: CGPoint) -> Int
    func handleKey(_ event: LoomInputEvent) -> Bool
    func performCommand(_ name: String) -> Bool
}

public extension LoomDocumentTextInput {
    func handleKey(_ event: LoomInputEvent) -> Bool { false }
}

extension LoomView {
    func takesKey(_ event: LoomInputEvent) -> Bool {
        guard let input = documentTextInput else { return false }
        let isComposing = input.markedRange.location != NSNotFound
        if !isComposing, input.handleKey(event) { return true }
        if isComposing, ["delete", "escape"].contains(LoomKeyNames.navigation(event.keyCode)) {
            let current = NSRange(location: NSNotFound, length: 0)
            input.mark("", selecting: current, replacing: current)
            return true
        }
        guard let command = TextEditorKeys.command(for: event) else { return false }
        if !input.performCommand(command), command == "copy:", !copySelectedText() { _ = selectedText.map(LoomTypesetEditor.copiesText) }
        return true
    }
}

extension LoomViewWindow {
    public var focusedTextInput: LoomView? { (focusTarget as? LoomView).flatMap { $0.documentTextInput == nil ? nil : $0 } }

    public var isPressingText: Bool { LoomPortableInput.shared.pressedText?.window === self }

    func takesTextPress(_ event: LoomInputEvent) -> Bool? {
        guard event.eventKind == .primaryDragged || event.eventKind == .primaryUp, isPressingText else { return nil }
        let view = LoomPortableInput.shared.pressedText
        if event.eventKind == .primaryUp { LoomPortableInput.shared.pressedText = nil }
        return view?.takesOffered(event) == true
    }
}
#endif

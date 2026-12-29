import LoomCore

extension LoomHostedField {
    static func edit(_ field: Element, in source: LoomRustSession, editor: Value?, text: @autoclosure () -> String,
                     secret: (Value) -> Void, current: @autoclosure () -> Bool) -> (text: String, replace: Bool)? {
        if !field.style.secretField.isEmpty {
            secret(.string(text()))
            return nil
        }
        if let editor {
            guard source.pageSession?.accept([.string("writeField"), editor, .string(text())]) != nil else { return nil }
        } else { source.write(.string(text()), to: field) }
        guard current() else { return nil }
        let binding = field.style.binding
        let bound = binding.map { source.slotValue(Int($0)).text } ?? field.style.text
        return (bound, binding != nil && bound != text())
    }
}

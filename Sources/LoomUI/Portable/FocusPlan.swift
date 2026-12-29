import LoomCore

enum FocusPlan {
    enum Request { case ignore, clear, focus }

    enum Responder<Control, Field> {
        case control(Control)
        case field(Field)
        case view

        var keepsRing: Bool {
            switch self { case .control: false; case .view, .field: true }
        }
    }

    static func takesText(_ e: Element) -> Bool { e.kind == .textField || e.kind.isFieldInput }

    static func request(_ e: Element?, isPassive: @autoclosure () -> Bool) -> Request {
        guard let e else { return .clear }
        return isPassive() || e.style.disabled && takesText(e) ? .ignore : .focus
    }

    static func responder<Control, Field>(for e: Element, control: (Element) -> Control?, field: (Element) -> Field?) -> Responder<Control, Field> {
        if takesText(e), let control = control(e) { return .control(control) }
        if e.kind == .textField, let field = field(e) { return .field(field) }
        return .view
    }

    static func holdsResponder(_ e: Element, input: @autoclosure () -> Element?, viewResponds: @autoclosure () -> Bool) -> Bool {
        takesText(e) ? input() === e : viewResponds()
    }

    static func input(isInWindow: Bool, responding: @autoclosure () -> Element?, focused: Element?) -> Element? {
        isInWindow ? responding() : focused.flatMap { takesText($0) ? $0 : nil }
    }

    static let focusedFieldSlot = "$focusedField"

    static func publish(_ e: @autoclosure () -> Element?, after last: String, in runtime: LoomRustSession, keep: (String) -> Void) {
        guard runtime.document.slot(named: focusedFieldSlot) != nil, let id = published(e(), after: last) else { return }
        keep(id)
        runtime.set(focusedFieldSlot, .string(id))
    }

    static func published(_ e: Element?, after last: String) -> String? {
        let id = e.flatMap(LoomFocusTraversal.fieldId) ?? ""
        return id == last ? nil : id
    }
}

import LoomCore

public extension LoomView {
    static func keyName(_ event: LoomInputEvent) -> String? { LoomKeyNames.navigation(event.keyCode) }

    static let keyFieldKeyCodes: [UInt16] = [48, 123, 124]

    func keyFieldTakes(_ keyCode: UInt16) -> Bool { LoomView.keyFieldKeyCodes.contains(keyCode) && focusesKeyField }

    func reservesNavigationKey(_ name: String) -> Bool {
        window?.focusTarget === self && !focusesKeyField && LoomDocumentModal.allowsKeys(self) && (name == "tab" ? focused != nil : focusTakesKey(name))
    }

    internal func focusTakesKey(_ name: String) -> Bool {
        guard focused != nil, let focusHandle else { return false }
        return presentedPage?.focusTakes(name, from: focusHandle) != false
    }

    func passEvent() {
        eventPassed = true
        #if LOOM_PORTABLE
        surface.passEvent()
        #endif
    }

    @discardableResult
    func handleTaking(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        if name == "key" || name == "fieldKey", !LoomDocumentModal.allowsKeys(self) { return false }
        let outer = eventPassed
        eventPassed = false
        defer { eventPassed = outer }
        return handle(name, arguments, directInput: directInput) && !eventPassed
    }

    func fieldKey(_ name: String, send: Bool) -> Bool {
        guard runtime.hasHandler("fieldKey"), let id = focusedFieldId else { return false }
        return handleTaking("fieldKey", [.string(name), .string(id), .bool(send)])
    }
}

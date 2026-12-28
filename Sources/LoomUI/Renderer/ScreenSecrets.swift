import CLoomHost
import LoomCore

extension Screen {
    public func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, type.setSecret(text, for: name) else { return }
        holdsOldSecrets = true
        for known in type.secretTexts.values where known.name == name {
            known.element?.textLayout = nil
            (known.element?.renderObject as? Look)?.forgetText()
        }
        runtime.root.forEachInSubtree { e in
            if e.kind == .text, e.style.secretText == name { e.invalidateLayout() }
        }
        loom_host_redraw()
    }

    private func forgetOldSecrets() {
        guard holdsOldSecrets else { return }
        holdsOldSecrets = false
        for known in type.secretTexts.values {
            guard let look = known.element?.renderObject as? Look else { continue }
            if look.forgetUndrawnText(generation: type.looks, turn: painter.turn) { holdsOldSecrets = true }
        }
    }

    func forgetDrawnSecrets() {
        lifted.values.forEach { $0.forgetOldSecrets() }
        raised.values.forEach { $0.screen.forgetOldSecrets() }
        nested.values.forEach { $0.forgetOldSecrets() }
        if !painter.awaitsParts { forgetOldSecrets() }
    }
}

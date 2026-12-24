import LoomCore

extension LoomView {
    static let environmentDirectionSlot = "env.rtl"

    func syncEnvironmentDirection() {
        guard layoutEngine.rightToLeft || runtime.value(of: LoomView.environmentDirectionSlot) == .bool(true) else { return }
        runtime.set(LoomView.environmentDirectionSlot, .bool(layoutEngine.rightToLeft))
    }

    func turnLayout(rightToLeft: Bool) -> Bool {
        guard layoutEngine.rightToLeft != rightToLeft else { return false }
        layoutEngine.rightToLeft = rightToLeft
        syncEnvironmentDirection()
        runtime.root.invalidateSubtreeLayout()
        return true
    }
}

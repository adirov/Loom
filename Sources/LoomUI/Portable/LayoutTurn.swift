import LoomCore
import LoomNavigation

extension LoomView {
    static let environmentDirectionSlot = "env.rtl"
    private static var liveViews = LoomWeakSet<LoomView>()
    static var liveSplits = LoomWeakSet<LoomSplit>()
    static var liveSections = LoomWeakSet<LoomSections>()

    @_spi(LoomDesktop) public static func flightViews(in window: LoomHostWindow) -> [LoomView] {
        liveViews.live.filter { $0.window === window && $0.runtime.document.hasFlightTargets }
    }

    public static var interfaceRightToLeft: Bool { LoomNavigationStage.rightToLeft }

    public static func setInterfaceRightToLeft(_ on: Bool) {
        guard LoomNavigationStage.rightToLeft != on else { return }
        LoomNavigationStage.rightToLeft = on
        for view in liveViews.live { view.applyLayoutDirection() }
        for split in liveSplits.live { split.needsLayout = true }
        for section in liveSections.live { section.view.needsLayout = true }
    }

    func registerLayoutDirection() {
        LoomView.liveViews.insert(self)
        guard isRightToLeftLayout else { return }
        layoutEngine.rightToLeft = true
        syncEnvironmentDirection()
    }

    func syncEnvironmentDirection() {
        guard layoutEngine.rightToLeft || runtime.value(of: LoomView.environmentDirectionSlot) == .bool(true) else { return }
        runtime.set(LoomView.environmentDirectionSlot, .bool(layoutEngine.rightToLeft))
    }

    func applyLayoutDirection() {
        if turnLayout(rightToLeft: isRightToLeftLayout), committed { forceUpdate() }
    }

    func turnLayout(rightToLeft: Bool) -> Bool {
        guard layoutEngine.rightToLeft != rightToLeft else { return false }
        layoutEngine.rightToLeft = rightToLeft
        syncEnvironmentDirection()
        runtime.root.invalidateSubtreeLayout()
        return true
    }
}

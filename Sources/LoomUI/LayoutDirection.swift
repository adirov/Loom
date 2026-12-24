import Foundation
import LoomCore
import LoomNavigation

extension LoomView {
    private static var liveViews = LoomWeakSet<LoomView>()
    static var liveSplits = LoomWeakSet<LoomSplit>()
    static var liveSections = LoomWeakSet<LoomSections>()

    public static var interfaceRightToLeft: Bool { LoomNavigationStage.rightToLeft }

    public static func setInterfaceRightToLeft(_ on: Bool) {
        guard LoomNavigationStage.rightToLeft != on else { return }
        LoomNavigationStage.rightToLeft = on
        for view in liveViews.live { view.applyLayoutDirection() }
        for split in liveSplits.live { split.needsLayout = true }
        for section in liveSections.live { section.view.markNeedsLayout() }
    }

    func registerLayoutDirection() {
        LoomView.liveViews.insert(self)
        guard isRightToLeftLayout else { return }
        layoutEngine.rightToLeft = true
        syncEnvironmentDirection()
    }

    func applyLayoutDirection() {
        guard turnLayout(rightToLeft: isRightToLeftLayout) else { return }
        renderer.detach(runtime.root)
        update(force: true)
    }
}

import CLoomBridge

package enum LoomMenuWindowDismissalPolicy {
    package struct Candidate: Equatable {
        package let isSelf: Bool, isVisible: Bool, canBecomeMain: Bool

        package init(isSelf: Bool, isVisible: Bool, canBecomeMain: Bool) {
            (self.isSelf, self.isVisible, self.canBecomeMain) = (isSelf, isVisible, canBecomeMain)
        }

        var window: LoomMenuWindow { .init(same: isSelf, visible: isVisible, main: canBecomeMain) }
        package var isEligible: Bool { loom_menu_eligible(window) }
    }

    package enum MainRestoration: Equatable {
        case previousMain, keyWindow, none
    }

    package static func restoration(
        tookMain: Bool, appActive: Bool, currentMainIsSelf: Bool, currentMainVisible: Bool, previousMain: Candidate?, keyWindow: Candidate?
    ) -> MainRestoration {
        let main = loom_menu_main(tookMain, appActive, currentMainIsSelf, currentMainVisible, previousMain?.window ?? .init(), keyWindow?.window ?? .init())
        return main == 1 ? .previousMain : main == 2 ? .keyWindow : .none
    }
}

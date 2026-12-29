import Foundation

public enum LoomButtonStatePlan {
    public static func defaultFeedback(enabled: Bool, disabled: Bool, isButton: Bool, hasOnTap: Bool, role: String) -> Bool {
        enabled && !disabled && (isButton || (hasOnTap && role == "button"))
    }

    public static func defaultHoverFeedback(hoverFallback: Bool, defaultFeedback: @autoclosure () -> Bool) -> Bool {
        hoverFallback && defaultFeedback()
    }

    public static func skipsBackgroundForControl(isSlider: Bool, isProgress: Bool, isStepSlider: Bool) -> Bool {
        isSlider || isProgress || isStepSlider
    }
}

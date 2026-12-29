import Foundation
import LoomCore

public enum LoomAccessibilityDisplay {
    public static var reduceMotion = { LoomView.input.reducesMotion }
    public static var reduceTransparency = { LoomView.input.reducesTransparency }
    private static let settings = LoomDisplaySettings(reduceMotion: { reduceMotion() },
                                                      reduceTransparency: { reduceTransparency() })
    private static let observer = LoomView.input.onAccessibilityChange { refresh() }

    private static let motionSource: Void = {
        LoomStandardLibrary.reduceMotionSource = (
            current: { LoomView.input.reducesMotion },
            observe: { LoomView.input.onAccessibilityChange($0).cancel })
    }()

    static func installMotionSource() {
        _ = motionSource
    }

    static func seeded(_ state: [String: Value], for document: Document) -> [String: Value] {
        installMotionSource()
        return settings.seeded(state, for: document)
    }

    static func adopt(_ runtime: LoomRustSession) {
        if settings.adopt(runtime) || LoomRustPage.isOn { _ = observer }
    }

    public static func refresh() {
        settings.refresh()
        guard LoomRustPage.isOn else { return }
        let reduced = reduceMotion()
        for page in LoomRustSession.pages { page.reducesMotion = reduced }
    }
}

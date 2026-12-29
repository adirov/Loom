import CLoomHost
import LoomCore

public enum SystemDisplay {
    static let settings = LoomDisplaySettings(reduceMotion: { LoomStandardLibrary.reduceMotion },
                                              reduceTransparency: { GlassSetting.reducesTransparency })
    private static var stop: (() -> Void)?
    private static var told = false

    public static func follow(reduceTransparency: @escaping () -> Bool, observe: (@escaping () -> Void) -> () -> Void) {
        GlassSetting.systemReducesTransparency = reduceTransparency()
        refresh()
        stop?()
        stop = observe {
            GlassSetting.systemReducesTransparency = reduceTransparency()
            refresh()
            loom_host_redraw()
        }
    }

    public static func followRenderer() {
        guard GlassSetting.reducesTransparency != told else { return }
        refresh()
        loom_host_redraw()
    }

    private static func refresh() {
        told = GlassSetting.reducesTransparency
        settings.refresh()
    }

    static func adopt(_ runtime: LoomRustSession, given state: [String: Value]) {
        guard state[LoomDisplaySettings.motionSlot] == nil, state[LoomDisplaySettings.transparencySlot] == nil else { return }
        _ = settings.adopt(runtime)
    }
}

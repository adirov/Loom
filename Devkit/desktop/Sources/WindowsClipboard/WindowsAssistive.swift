#if LOOM_PLATFORM_SERVICES
import CLoomHost
import HostInput
import PlatformWindows

extension HostAssistive: WindowsAssistiveSource {
    convenience init(window: @escaping () -> UInt64 = { 0 }) {
        #if os(Windows)
        self.init(announce: { _, text in WindowsPlatform.onMain { WindowsPlatform.speak(text) } }, window: window)
        #else
        self.init(screenReader: { false }, start: { _ in }, stop: {}, announce: { _, text in WindowsPlatform.speak(text) }, window: window)
        #endif
    }

    public func currentAssistiveState() -> WindowsAssistiveState {
        WindowsAssistiveState(screenReaderEnabled: screenReaderEnabled)
    }
}
#endif

#if LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import HostInput
#if os(Windows)
import IsolatedProcess
import WinSDK
#endif
import PlatformServices
import PlatformWindows

public final class WindowsPlatform: HostServices {
    public static var speak: (String) -> Void = { _ in }
    #if os(Windows)
    package static var makeSharePreview: () -> PlatformShareSurface? = { nil }
    private static var idle: WindowsIdleTime?
    #endif
    public let base: PlatformServicing
    private let helpers: PlatformServicing
    private let host: WindowsHostApplication?
    private let clipboard: Clipboard
    public let notifications: PlatformNotifications
    public let pasteboard: PlatformPasteboard
    public let screens: PlatformScreens
    public let workspace: PlatformWorkspace
    public let filePanels: PlatformFilePanels
    public let filePreviews: PlatformFilePreviews?
    public let mediaControls: PlatformMediaControls
    public let input: PlatformInput
    public let network: PlatformNetwork
    public let power: PlatformPower
    public let memoryPressure: PlatformMemoryPressure
    public let application: PlatformApplication
    public let sounds: PlatformSounds
    public let callSound: PlatformCallSound
    public let processUsage: PlatformProcessUsage
    public let accessibility: PlatformAccessibility
    public let secrets: PlatformSecrets
    public let cursor: PlatformCursor
    public let capturePermissions: PlatformCapturePermissions
    #if os(Windows)
    public let screenSharing: PlatformScreenSharing?
    public let captureProtection: PlatformCaptureProtection
    public let sharing: PlatformSharing
    public let audio: PlatformAudio
    public let speech: PlatformSpeech
    public let codeSigning: PlatformCodeSigning
    public let passkeys: PlatformPasskeys
    private let devices: WindowsCaptureDevices
    public var captureDevices: PlatformCaptureDevices { devices }

    public func makeCameraSession(uniqueID: String) -> PlatformCameraSession? {
        devices.makeCameraSession(uniqueID: uniqueID, permissions: capturePermissions, host: HostCapture())
    }

    public func makeStoryCamera() -> PlatformStoryCamera? { storyCamera() }

    public func cameraVideoRecorder(queue: DispatchQueue) -> PlatformCameraVideoRecorder? {
        PortableCameraRecorder(queue: queue, makeWriter: HostMovieWriter.init)
    }

    public var videoMessageMovies: PlatformVideoMessageMovies? { roundMessages(makeWriter: HostMovieWriter.init, join: HostMovieJoin.start) }

    public func makeMediaPlayer() -> PlatformMediaPlayer? { PortableMediaPlayer(surface: CameraRecording.makeLayer()) { HostFilm($0, $1, $2, $3) } }
    public func makeLoopingVideoPlayer(url: URL, range: PlatformMediaRange?) -> PlatformLoopingVideoPlayer? {
        PortableLoopingVideoPlayer(url: url, range: range, surface: CameraRecording.makeLayer()) { HostFilm($0, $1, $2, $3) }
    }

    public func makeVideoEncoder(_ configuration: PlatformVideoEncoderConfiguration) -> PlatformVideoEncoder? { HostVideoEncoder(configuration) }
    public func makeVideoEditSession(url: URL) -> PlatformVideoEditSession? { HostVideoEditSession(url) }
    public func makeVideoFileExport(_ request: PlatformVideoFileExportRequest) -> PlatformVideoFileExport? { HostVideoFileExport(request) }
    #endif
    public let location: PlatformLocation
    public let userVerification: PlatformUserVerification
    public let webViews: PlatformWebViews?
    #if os(Windows)
    public var systemProxy: PlatformSystemProxy { WindowsSystemProxy.system }
    public var biometricsAvailable: Bool { userVerification.biometry.isAvailable }
    #else
    public var biometricsAvailable: Bool { base.biometricsAvailable }
    #endif

    init(_ owner: ClipboardOwner, notifications: PlatformNotifications? = nil, idle: (() -> TimeInterval)? = nil, tray: TrayOwner? = nil, appearance: WindowsAppearanceCenter? = nil, taskbar: Taskbar? = nil,
         secrets: PlatformSecrets? = nil, webViews: PlatformWebViews? = nil, keyboard: WindowsKeyboardLanguages? = nil, shortcuts: DesktopShortcutMonitor? = nil, assistive: WindowsAssistiveSource? = nil,
         filePreviews: WindowsFilePreviewBus? = nil, links: WindowsLinkHandler? = nil, microphone: WindowsMicrophoneHost? = nil, callSound: WindowsCallSoundHost? = nil, address: @escaping () -> Data? = { nil },
         base: PlatformServicing = Platform.current, isolatedHelpers: IsolatedBackend? = nil) {
        self.base = base
        helpers = isolatedHelpers.map { Platform.headless(isolatedHelpers: $0) } ?? base
        self.secrets = secrets ?? base.secrets
        self.webViews = webViews ?? base.webViews
        self.notifications = notifications ?? base.notifications
        input = idle.map { [base] in
            HostInput(base: base.input, idle: $0, languages: { keyboard.map { ($0.keyboardLanguages, $0.keyboardLanguage) } },
                      selectionDidChange: keyboard?.keyboardSelectionDidChange, shortcuts: shortcuts)
        } ?? base.input
        let items = tray.map { StatusItems(owner: $0, title: ProcessInfo.processInfo.processName) }
        let appHost = items == nil && appearance == nil && taskbar == nil ? nil
            : WindowsHostApplication(base: base.application, makeStatusItem: items?.make, appearance: appearance, taskbar: taskbar)
        host = appHost
        application = appHost.map { WindowsApplication(host: $0) } ?? base.application
        accessibility = appearance.map {
            let source = assistive ?? HostAssistive(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 })
            #if os(Windows)
            return WindowsAccessibility(appearance: $0, assistive: source, deliver: Self.onMain)
            #else
            return WindowsAccessibility(appearance: $0, assistive: source)
            #endif
        } ?? base.accessibility
        clipboard = Clipboard(owner)
        pasteboard = WindowsPasteboard(transport: ClipboardTransport(clipboard))
        #if os(Windows)
        let microphoneHost = microphone ?? HostMicrophone()
        devices = WindowsCaptureDevices(microphone: microphoneHost)
        let shell = WindowsWorkspace(shell: HostShell(), events: WindowsSessionEvents(bus: HostSessionEvents(), deliver: Self.onMain),
                                     base: base.workspace, fileIcons: HostFileIcons(), processShell: HostProcessShell(),
                                     thumbnails: WindowsFileThumbnails(shell: HostFileThumbnails()), deliver: Self.onMain)
        shell.linkHandler = links
        workspace = shell
        screens = HostDisplays().makeScreens()
        screenSharing = WindowsScreenSharing(host: HostScreenShare(), makeSurface: Self.makeSharePreview, schedule: { Self.repeating(every: 2, $0) })
        captureProtection = WindowsCaptureProtection(build: ProcessInfo.processInfo.operatingSystemVersion.patchVersion) { loom_shield_window(UInt64($0), $1) }
        filePanels = WindowsFilePanels(driver: HostFileDialogs(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }), deliver: Self.onMain)
        let previewBus = filePreviews ?? HostFilePreviews(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 })
        self.filePreviews = WindowsFilePreviews(bus: previewBus, workspace: workspace, deliver: Self.onMain)
        sharing = DesktopSharing(transport: HostShare())
        mediaControls = WindowsMediaControls(host: HostMediaControls())
        network = WindowsNetwork(source: HostNetwork(), address: address)
        power = WindowsPower(source: HostPower())
        memoryPressure = WindowsMemoryPressure(source: HostMemory(), schedule: { Self.repeating(every: 10, $0) })
        capturePermissions = WindowsCapturePermissions(host: HostCapture(), deliver: Self.onMain)
        location = WindowsLocation(host: HostLocation(), onMain: Self.onMain)
        processUsage = WindowsProcessUsage(times: HostProcessUsage.times, privateBytes: HostProcessUsage.privateBytes)
        let feedback = WindowsFeedback(cursorHost: HostSounds(), soundHost: HostSounds())
        sounds = feedback
        audio = base.audio is UnavailableAudio ? WindowsAudio() : base.audio
        codeSigning = WindowsCodeSigning()
        speech = WindowsSpeech(host: HostSpeech(), onMain: Self.onMain)
        self.callSound = callSound.map { WindowsCallSound(host: $0, microphone: microphoneHost) } ?? WindowsCallSound(microphone: microphoneHost)
        userVerification = WindowsUserVerification(host: HostHello(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }), onMain: Self.onMain)
        passkeys = WindowsPasskeys(host: HostPasskeys(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }), onMain: Self.onMain)
        cursor = HostCursor(over: feedback)
        #else
        workspace = base.workspace
        screens = base.screens
        filePanels = base.filePanels
        self.filePreviews = filePreviews.map { [workspace] in WindowsFilePreviews(bus: $0, workspace: workspace) } ?? base.filePreviews
        mediaControls = base.mediaControls
        network = base.network
        power = base.power
        memoryPressure = base.memoryPressure
        capturePermissions = base.capturePermissions
        location = base.location
        sounds = base.sounds
        self.callSound = callSound.map { WindowsCallSound(host: $0, microphone: microphone) } ?? base.callSound
        userVerification = base.userVerification
        processUsage = base.processUsage
        cursor = HostCursor(over: base.cursor)
        #endif
    }

    public static func run(_ loop: @escaping () -> Bool) -> Bool {
        guard let platform = Platform.current as? WindowsPlatform, let application = platform.application as? WindowsApplication else { return loop() }
        return platform.host?.run(application, loop) ?? loop()
    }

    #if os(Windows)
    public static func drain() { loom_host_run_main_queue() }

    static func onMain(_ work: @escaping () -> Void) {
        DispatchQueue.main.async(execute: work)
        loom_host_signal()
    }

    static func repeating(every seconds: TimeInterval, _ read: @escaping () -> Void) -> PlatformObservation {
        PlatformBlockObservation.repeating(every: seconds) {
            read()
            loom_host_signal()
        }
    }
    #endif

    public func isolatedService(_ helper: IsolatedHelper) -> IsolatedService { helpers.isolatedService(helper) }

    public static func copy(_ text: String) -> Bool {
        (Platform.current as? WindowsPlatform)?.clipboard.copy(text) ?? Platform.current.pasteboard.copy(text)
    }

    #if os(Windows)
    static func systemIdleTime() -> WindowsIdleTime {
        WindowsIdleTime(lastInput: { UInt32(exactly: loom_idle_last_input()) }, ticks: { loom_idle_ticks() })
    }

    static func place(_ name: String, of app: String) -> URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent(app).appendingPathComponent(name)
    }

    static func secrets(app: String, earlier: String? = nil) -> PlatformSecrets? {
        func secrets(_ app: String) -> PlatformSecrets? { place("Secrets", of: app).map { WindowsSecrets(folder: $0, protection: HostDataProtection()) } }
        guard let own = secrets(app) else { return nil }
        guard let earlier, earlier != app, let old = secrets(earlier), let taken = place("secrets-from-" + earlier, of: app) else { return own }
        return InheritedSecrets(own: own, earlier: old, taken: taken)
    }

    static func webViews(app: String) -> PlatformWebViews? {
        guard HostWebViews.isAvailable else { return nil }
        return place("Web", of: app).map { WindowsWebViews(host: HostWebViews(folder: $0)) }
    }

    public static var describeUnread: (Int32) -> String = { "\($0) unread" }

    public static func inputReceived() { idle?.inputReceived() }

    public static func install(app: String = "org.telegram.loom.desktop", name: String = "LoomDesktop", program: String? = nil, earlier: String? = nil, icon: String? = nil,
                               microphone: WindowsMicrophoneHost? = nil, address: @escaping () -> Data? = HostAddress.current) {
        let idle = systemIdleTime()
        WindowsPlatform.idle = idle
        loom_input_observe { WindowsPlatform.idle?.inputReceived() }
        if let shaders = place("Shaders", of: app) { loom_host_keep_shaders(shaders.path) }
        let notifications = HostToastBus.connect(app: app, name: name, icon: icon).map { WindowsNotificationCenter(bus: $0, deliver: onMain) }
        let platform = WindowsPlatform(NativeOwner(), notifications: notifications, idle: { idle.current }, tray: NativeTray.shared,
                                       appearance: WindowsAppearanceCenter(source: HostAppearance(), deliver: onMain),
                                       taskbar: .host(describeUnread: { describeUnread($0) }), secrets: secrets(app: app, earlier: earlier), webViews: webViews(app: app),
                                       keyboard: HostKeyboard.connect(), shortcuts: WindowsGlobalShortcuts(host: HostShortcuts(), onMain: onMain),
                                       links: program.map { WindowsLinkHandler(executable: $0, registry: HostRegistry()) }, microphone: microphone, address: address,
                                       base: (Platform.current as? WindowsPlatform)?.base ?? Platform.current, isolatedHelpers: ProcessIsolatedBackend(directory: IsolatedHelper.programs))
        Platform.install(platform)
        HostDisplays.follow()
    }
    #endif
}
#endif

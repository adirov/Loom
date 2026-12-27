import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices
import PlatformWindows

public final class LinuxPlatform: HostServices {
    public static var filmEncoders: PlatformMovieEncoders?
    private static var idle: LinuxIdleTime?
    public let base: PlatformServicing
    private let fprintVerification: FprintUserVerification?
    private let host: HostApplication
    private let linux: LinuxApplication
    public let filePanels: PlatformFilePanels
    public let notifications: PlatformNotifications
    public let workspace: PlatformWorkspace
    public let screens: PlatformScreens
    public let filePreviews: PlatformFilePreviews?
    public let input: PlatformInput
    public let mediaControls: PlatformMediaControls
    public let screenSharing: PlatformScreenSharing?
    private let fallbackSearchIndex: PlatformSearchIndex
    private let searchLock = NSLock()
    private var search: GnomeSearchProvider?
    public var searchIndex: PlatformSearchIndex { searchLock.withLock { search ?? fallbackSearchIndex } }
    public let location: PlatformLocation
    public let network: PlatformNetwork
    public let systemProxy: PlatformSystemProxy
    public var application: PlatformApplication { linux }
    public let capturePermissions: PlatformCapturePermissions
    private let devices: LinuxCaptureDevices
    private let camera: LinuxCameraHost
    public var captureDevices: PlatformCaptureDevices { devices }
    public let accessibility: PlatformAccessibility
    public let sounds: PlatformSounds
    public let secrets: PlatformSecrets
    public let processUsage: PlatformProcessUsage = LinuxProcessUsage()
    public let memoryPressure: PlatformMemoryPressure
    public let power: PlatformPower = LinuxPower(bus: HostPowerBus.shared)
    public let pasteboard: PlatformPasteboard
    public let cursor: PlatformCursor
    private let web: HostWebViews?
    public var webViews: PlatformWebViews? { web.flatMap { $0.isAvailable ? $0.views : nil } ?? base.webViews }
    public var userVerification: PlatformUserVerification { fprintVerification ?? base.userVerification }
    public let fonts: PlatformFonts = LinuxFonts()
    public var biometricsAvailable: Bool { fprintVerification?.biometry.isAvailable ?? base.biometricsAvailable }

    init(portal: (PortalBus & PortalWorkspaceBus & PortalLocationBus & PortalInhibitBus & PortalCameraBus & PortalAppearanceBus & PortalMemoryBus & PortalNetworkBus & PortalProxyBus)?, notifications: DesktopNotificationBus?, monitors: LinuxDisplaySource?, idle: LinuxIdleTime, media: HostMediaBus? = nil, status: StatusNotifierBus? = nil, launcher: LinuxLauncherBadge? = nil, sounds: HostSounds? = nil, secrets: SecretServiceBus? = nil, keyboard: HostKeyboard? = nil, previewer: LinuxPreviewerBus? = nil, clipboard: DesktopClipboardBus? = nil, control: HostWindowControl = HostWindowControl(), fprint: FprintBus? = nil, session: DesktopSessionBus? = nil, web: HostWebViews? = nil, shortcuts: DesktopShortcutMonitor? = nil, assistive: HostAssistive? = nil, screenCast: PortalScreenCastBus? = nil, environment: [String: String] = ProcessInfo.processInfo.environment, devices: LinuxCaptureDevices = LinuxCaptureDevices(microphone: HostMicrophone.bus), camera: LinuxCameraHost? = nil, permissions: PlatformCapturePermissions? = nil, address: @escaping () -> Data? = HostAddress.current) {
        base = Platform.current
        self.web = web
        fprintVerification = fprint.map { FprintUserVerification(bus: $0, deliver: HostMainQueue.async) }
        cursor = HostCursor(over: base.cursor)
        pasteboard = clipboard.map { DesktopPasteboard(bus: $0, encodePNG: HostClipboardBus.png, schedule: HostMainQueue.async) } ?? base.pasteboard
        workspace = portal.map { [base] in
            let events = session.map { DesktopSessionEvents(bus: $0, deliver: HostMainQueue.async) }
            return PortalWorkspace(bus: $0, base: base.workspace, processShell: HostPrograms(), sessionEvents: events, deliver: HostMainQueue.async)
        } ?? base.workspace
        filePreviews = previewer.map { [workspace] in LinuxFilePreviews(bus: $0, workspace: workspace, deliver: HostMainQueue.async) } ?? base.filePreviews
        filePanels = portal.map { PortalFilePanels(bus: $0) } ?? base.filePanels
        location = portal.map { PortalLocation(bus: $0) } ?? base.location
        network = portal.map { PortalNetwork(bus: $0, address: address) } ?? base.network
        systemProxy = LinuxSystemProxy(bus: portal)
        capturePermissions = permissions ?? portal.map { PortalCapturePermissions(bus: $0) } ?? base.capturePermissions
        self.devices = devices
        self.camera = camera ?? HostCamera(portal: portal != nil)
        self.notifications = notifications.map { DesktopNotificationCenter(bus: $0) } ?? base.notifications
        screens = monitors?.makeScreens() ?? base.screens
        input = HostInput(base: base.input, idle: { idle.current }, languages: keyboard?.languages ?? { nil }, shortcuts: shortcuts)
        mediaControls = media?.makeControls() ?? base.mediaControls
        screenSharing = base.screenSharing ?? screenCast.flatMap { LinuxWaylandScreenSharing.isWaylandSession(environment) ? LinuxWaylandScreenSharing(bus: $0) : nil }
        fallbackSearchIndex = (base as? LinuxPlatform)?.fallbackSearchIndex ?? base.searchIndex
        memoryPressure = HostMemoryPressure(LinuxMemoryPressure(bus: portal))
        let appearance = portal.map { PortalAppearance(bus: $0) }
        accessibility = appearance == nil && assistive == nil ? base.accessibility
            : LinuxAccessibility(source: PortalAccessibilitySource(appearance: appearance, contrast: portal as? PortalContrastBus, assistive: assistive),
                                 deliver: { Thread.isMainThread ? $0() : HostMainQueue.async($0) })
        self.sounds = sounds.map { LinuxFeedback(cursorHost: $0, soundHost: $0) } ?? base.sounds
        self.secrets = secrets.map { SecretServiceSecrets(bus: $0) } ?? base.secrets
        host = HostApplication(base: base.application, status: status, appearance: appearance, control: control)
        linux = LinuxApplication(host: host, launcher: launcher, displayAwake: portal.map { PortalDisplayAwake(bus: $0) })
    }

    public static var speak: (String) -> Void = { _ in }

    public static func run(_ loop: @escaping () -> Bool) -> Bool {
        guard let platform = Platform.current as? LinuxPlatform else { return loop() }
        defer {
            if platform.mediaControls is MprisMediaControls { HostMediaBus.shutdown() }
        }
        return platform.host.run(platform.linux, loop)
    }

    public func makeCameraSession(uniqueID: String) -> PlatformCameraSession? {
        devices.makeCameraSession(uniqueID: uniqueID, permissions: capturePermissions, host: camera)
    }

    private var openFilm: PlatformMovieOpener? {
        Self.filmEncoders.map { encoders in { PortableMovieWriter($0, $1, encoders) } }
    }

    public func makeStoryCamera() -> PlatformStoryCamera? { storyCamera() }

    public func cameraVideoRecorder(queue: DispatchQueue) -> PlatformCameraVideoRecorder? {
        openFilm.map { PortableCameraRecorder(queue: queue, makeWriter: $0) } ?? base.cameraVideoRecorder(queue: queue)
    }

    public var videoMessageMovies: PlatformVideoMessageMovies? {
        guard let editing = base.mediaEditing, let openFilm else { return base.videoMessageMovies }
        return roundMessages(makeWriter: openFilm) { HostFilmJoin.start(editing, $0, range: $1, to: $2, completion: $3) }
    }

    public static func copyThroughPasteboard() -> ((String) -> Bool)? {
        guard let board = Platform.current.pasteboard as? DesktopPasteboard else { return nil }
        return { board.copy($0) }
    }

    static func isWaylandSession(_ environment: [String: String]) -> Bool {
        environment["XDG_SESSION_TYPE"] == "wayland" || environment["WAYLAND_DISPLAY"]?.isEmpty == false
    }

    static func systemIdleTime(environment: [String: String] = ProcessInfo.processInfo.environment) -> LinuxIdleTime {
        LinuxIdleTime(isWaylandSession: isWaylandSession(environment), mutter: { UInt64(exactly: loom_idle_mutter()) }, screenSaver: { UInt32(exactly: loom_idle_screen_saver()) })
    }

    static func globalShortcuts(environment: [String: String] = ProcessInfo.processInfo.environment) -> DesktopShortcutMonitor? {
        guard !isWaylandSession(environment), environment["DISPLAY"]?.isEmpty == false else { return nil }
        return WindowsGlobalShortcuts(host: HostShortcuts(), onMain: HostMainQueue.async)
    }

    private func reconfigureSearch(_ endpoint: (busName: String, objectPath: String)?) -> Bool {
        var previous: GnomeSearchProvider?
        let changed = searchLock.withLock {
            guard endpoint != nil || search != nil else { return false }
            previous = search
            search = HostSearchBus.install(endpoint)
            return true
        }
        withExtendedLifetime(previous) {}
        return changed
    }

    static func capturePermissions(portal: PortalCameraBus?, base: PlatformCapturePermissions) -> PlatformCapturePermissions {
        portal.map { PortalCapturePermissions(bus: $0) } ?? CapturePermissionsWithoutPortal(camera: base)
    }

    @discardableResult public static func install(app: String? = nil, icon: String? = nil, searchProvider: (busName: String, objectPath: String)? = nil) -> Bool {
        if let picture = icon.flatMap({ HostFiles.picture(at: $0, pixels: 256) }) {
            HostWindowIcon.fallback = HostProgramIcon(picture.image)
            HostWindowIcon.show(nil)
        }
        if let platform = Platform.current as? LinuxPlatform, platform.reconfigureSearch(searchProvider) { return true }
        let portal = HostPortalBus.connect()
        let notifications = HostNotificationBus.connect()
        let monitors = HostMonitors.connect()
        let media = HostMediaBus.connect()
        let status = HostStatusBus.connect()
        let launcher = HostLauncher.connect()
        let secrets = HostSecretBus.connect()
        let keyboard = HostKeyboard.connect()
        let previewer = HostPreviewer.connect()
        let clipboard = HostClipboardBus.connect()
        let fprint = HostFprintBus.connect()
        let idle = systemIdleTime()
        loom_host_identify(HostLauncher.applicationID())
        LinuxPlatform.idle = idle
        loom_input_observe { LinuxPlatform.idle?.inputReceived() }
        let platform = LinuxPlatform(portal: portal, notifications: notifications, monitors: monitors, idle: idle, media: media, status: status, launcher: launcher, sounds: HostSounds(), secrets: secrets, keyboard: keyboard, previewer: previewer, clipboard: clipboard, fprint: fprint, session: LinuxSessionBus(host: HostSessionBus.shared), web: HostWebViews.installed(app: app), shortcuts: globalShortcuts(),
                                     assistive: HostAssistive(announce: { _, text in HostMainQueue.async { speak(text) } }), screenCast: portal,
                                     permissions: capturePermissions(portal: portal, base: Platform.current.capturePermissions))
        platform.search = HostSearchBus.install(searchProvider)
        Platform.install(platform)
        return portal != nil || notifications != nil || monitors != nil || media != nil || status != nil || launcher != nil || secrets != nil || keyboard != nil || previewer != nil || clipboard != nil || fprint != nil
    }
}

private final class HostProgramIcon: PlatformApplicationIcon {
    private let image: PlatformImage
    var size: CGSize { CGSize(width: image.width, height: image.height) }

    init(_ image: PlatformImage) { self.image = image }

    func bitmap(pixelSize: CGSize) -> PlatformImage? {
        pixelSize == size ? image : image.resized(width: Int(pixelSize.width), height: Int(pixelSize.height))
    }
}

#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI
#if LOOM_PLATFORM_SERVICES && os(Linux)
import LinuxPortal
#endif
#if LOOM_PLATFORM_SERVICES
import PlatformServices
#endif

extension Desktop {
    #if os(Linux) || os(Android)
    static func runMainQueue() {
        for _ in 0..<16 where loom_host_main_queue_waits() || RunLoopAlarm.isDue { _ = RunLoop.main.run(mode: .default, before: .distantPast) }
    }
    #endif

    #if os(macOS)
    private static let requests = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0) { _, _ in
        PresentedWindows.shared.settle()
        if loom_host_asks() { loom_host_signal() }
    }
    #endif

    static func followMainQueue() {
        #if os(macOS)
        CFRunLoopAddObserver(CFRunLoopGetMain(), requests, .commonModes)
        #elseif os(Linux) || os(Android)
        guard loom_host_watch_main_queue() else { return }
        loom_host_attend { RunLoopAlarm.attend(Desktop.runMainQueue) }
        #else
        if loom_host_watch_main_queue({ RunLoopAlarm.ring() }) { RunLoopAlarm.ring() }
        #endif
        pause = { seconds in
            let end = Date().addingTimeInterval(seconds), arrival = ahead, movesTheShot = Shot.start != nil && nextFrame == nil
            defer { ahead = arrival }
            while Date() < end {
                if movesTheShot { ahead = arrival - min(seconds, max(0, end.timeIntervalSinceNow)) }
                _ = RunLoop.main.run(mode: .default, before: min(end, Date().addingTimeInterval(0.02)))
            }
        }
    }
}

extension DesktopStage {
    func show() {
        #if LOOM_PLATFORM_SERVICES
        hasPasteContent = { Platform.current.pasteboard.availableType(from: [.string, .rtf, .rtfd, .html, .png, .tiff, .pdf, .init("public.jpeg"), .fileURL, .fileNames]) != nil }
        #endif
        Desktop.stage = self
        Desktop.screen = screen
    }
}

public final class LoomHostProgram {
    public static let arguments: Set<String> = ["--size", "--min-size", "--place", "--scale", "--verbose", "--glass", "--shot", "--element", "--tree", "--click", "--tap", "--menu", "--hover", "--scroll", "--type", "--key",
                                                "--key-down", "--key-up", "--preedit", "--commit", "--drag", "--drop", "--select", "--swipe", "--pinch", "--wait", "--mouse-down", "--mouse-drag", "--mouse-up"]
    #if LOOM_PLATFORM_SERVICES && os(Linux)
    public static var filmEncoders: PlatformMovieEncoders? {
        get { LinuxPlatform.filmEncoders }
        set { LinuxPlatform.filmEncoders = newValue }
    }
    #endif
    public let size: CGSize
    public var staysInTray = false {
        didSet { loom_host_stay_in_tray(staysInTray) }
    }
    private let options: Options

    public init(_ arguments: [String], size: CGSize, identity: HostIdentity? = nil) throws {
        if let unknown = arguments.first(where: { $0.hasPrefix("--") && !Self.arguments.contains($0) }) { throw Failure("unknown option \(unknown)") }
        options = try Options(arguments, opensScreen: false)
        #if os(Linux) || os(Android) || os(Windows)
        ZoneData.install()
        #endif
        self.size = options.size ?? size
        #if os(Windows)
        SystemTimeZone.use()
        #endif
        Log.verbose = options.verbose
        GlassSetting.requested = options.glass
        Desktop.installPlatform(followsSystem: options.followsSystem, identity: identity)
        if options.shot == nil {
            HostAudio.install()
            Desktop.installSpeller(Speller.make())
        }
        Desktop.followMainQueue()
        if options.shot != nil { Desktop.beginShot() }
        DesktopStage.install(presenter: PresentedWindows.shared)
    }

    public func run(_ window: LoomViewWindow, title: String, buttons: CGPoint? = nil) throws -> Bool {
        window.root.frame.size = size
        let stage = try DesktopStage(window, title: title)
        stage.show()
        if let buttons { Desktop.main.coverTitleBar(buttons: buttons) }
        PresentedWindows.shared.start(with: stage)
        defer { PresentedWindows.shared.end() }
        return try Desktop.run(stage.screen, options)
    }
}

private final class PicturesWindow: LoomRenderWindow {
    let id: UInt32 = 0
    private(set) var session: UInt32 = 0
    var screen: Screen? { Desktop.screen }
    var shown: [Screen] { Desktop.screen.map { [$0] } ?? [] }
    var stage: DesktopStage? { Desktop.stage }
    var isActive: Bool { true }
    var isOccluded: Bool { false }
    var isFullScreen: Bool? { nil }
    var pointer: PointerCapture { .system }
    var announcements = Announcements()

    func perform<T>(_ work: () throws -> T) rethrows -> T { try work() }
    func retitle(_ title: String) {}
    func redraw() {}
    func wake(after seconds: Double) {}
    func pace(_ seconds: Double) {}
    func shield(_ isShielded: Bool) {}
    func signal() {}
    func setFullScreen(_ wanted: Bool?) {}
    func show(cursor: UInt32) {}
    func hold(cursor: UInt32?) {}
    func publish(_ field: RenderedField) { session = field.isOffered ? 0 : field.session }
    func offerSelection(_ text: String) {}
    func pasteSelection() {}
    func copy(_ text: String) {}
    func paste() {}
    func open(link: String) {}
    func dragFiles(_ paths: [String], from screen: Screen, picture: () -> (FlightPicture, CGRect)?) -> Bool { false }
}

public final class LoomHostPictures {
    public enum Pointer: UInt32 {
        case move = 0, down, up, leave = 3
    }

    public struct Modifiers: OptionSet {
        public let rawValue: UInt32
        public init(rawValue: UInt32) { self.rawValue = rawValue }
        public static let shift = Modifiers(rawValue: 1), control = Modifiers(rawValue: 2), option = Modifiers(rawValue: 4), command = Modifiers(rawValue: 8)
    }

    private struct Before {
        var drawsFrames: Bool
        var windows: (LoomRenderWindow, [LoomRenderWindow])
        var borrowsFonts: Bool
    }

    private static weak var live: LoomHostPictures?

    public let window: LoomViewWindow
    private let stage: DesktopStage
    private let host = PicturesWindow()
    private let before: Before
    private let thread = Thread.current

    public init(size: CGSize, title: String) throws {
        guard Self.live == nil else { throw Failure("a LoomHostPictures is alive already: a process has one at a time") }
        let before = Before(drawsFrames: Desktop.drawsFrames, windows: (RenderWindows.current, RenderWindows.all), borrowsFonts: loom_ink_begin())
        DesktopStage.install()
        let window = LoomViewWindow(size: size)
        do {
            stage = try DesktopStage(window, title: title)
        } catch {
            Self.restore(before)
            throw error
        }
        self.window = window
        self.before = before
        stage.show()
        (RenderWindows.current, RenderWindows.all) = (host, [host])
        Desktop.drawsFrames = true
        Self.live = self
    }

    deinit {
        precondition(Thread.current === thread, "LoomHostPictures is ended on the thread that made it")
        Self.restore(before)
    }

    private static func restore(_ before: Before) {
        Desktop.main.documents?.end()
        (Desktop.main.documents, Desktop.screen, Desktop.stage) = (nil, nil, nil)
        LoomView.makeSurface = nil
        LoomHostMotion.onNeedsFrame = nil
        (RenderWindows.current, RenderWindows.all) = before.windows
        Desktop.drawsFrames = before.drawsFrames
        if before.borrowsFonts { loom_ink_end() }
    }

    private var typing: Screen? {
        window.root.subviews.lazy.compactMap { ($0 as? LoomView)?.surface as? Screen }.first { $0.painter.field != nil }
    }

    var keyboardSession: UInt32 { typing?.painter.field?.session ?? host.session }

    private func onItsThread() {
        precondition(Thread.current === thread, "LoomHostPictures is used on the thread that made it")
    }

    public func resize(to size: CGSize) {
        onItsThread()
        window.root.frame.size = size
    }

    public func picture(scale: CGFloat, at time: Double = LoomHostClock.now) -> LoomPixelImage? {
        onItsThread()
        let size = window.root.frame.size
        loom_host_stage_frame(Float(size.width), Float(size.height), Float(scale), time, frame)
        return window.root.subviews.lazy.compactMap { $0 as? LoomView }.first?.snapshotImage(scale: scale)
    }

    public func pointer(_ kind: Pointer, at point: CGPoint, button: Int = 0, clicks: Int = 1, modifiers: Modifiers = []) {
        onItsThread()
        mouse(kind.rawValue, Float(point.x), Float(point.y), UInt32(max(0, min(2, button))), UInt32(max(1, min(3, clicks))), modifiers.rawValue)
    }

    public func wheel(at point: CGPoint, dx: Double, dy: Double, precise: Bool = false) {
        onItsThread()
        scroll(Float(point.x), Float(point.y), Float(dx), Float(dy), precise)
    }

    @discardableResult
    public func key(_ name: String, modifiers: Modifiers = []) -> Bool {
        onItsThread()
        guard let index = Screen.keys.firstIndex(of: name) else { return false }
        LoomDesktop.key(0, UInt32(index), modifiers.rawValue)
        return true
    }

    public func keyUp(_ name: String) {
        onItsThread()
        LoomDesktop.keyUp(name)
    }

    public func type(_ text: String) {
        onItsThread()
        for character in text {
            let typed = String(character)
            if letterOffered(0, typed) { continue }
            let session = keyboardSession
            if let screen = typing {
                screen.edit(0, session: session, range: nil, text: typed, selected: nil)
            } else {
                if Desktop.stage?.takesText(0, session: session, text: typed) == true { continue }
                Desktop.screen?.edit(0, session: session, range: nil, text: typed, selected: nil)
            }
        }
    }
}
#endif

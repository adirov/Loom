#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomRenderer
import LoomSpelling
import LoomUI
#if LOOM_PLATFORM_SERVICES
import HostInput
import PlatformServices
#if os(Linux)
import LinuxPortal
#elseif os(Windows)
import WindowsClipboard
#endif
#endif

public struct HostIdentity: Equatable {
    public var id: String, name: String, program: String?, earlierID: String?, icon: String?

    public init(id: String, name: String, program: String? = nil, earlierID: String? = nil, icon: String? = nil) { (self.id, self.name, self.program, self.earlierID, self.icon) = (id, name, program, earlierID, icon) }
}

extension Desktop {
    #if LOOM_PLATFORM_SERVICES
    static var displays: PlatformObservation?
    static var network: PlatformObservation?
    static var settings: [PlatformObservation] = []
    private static var appearance: PlatformObservation?

    static func followSystem() {
        let application = Platform.current.application
        SystemTheme.isDark = application.effectiveAppearance == .dark
        appearance = application.observeAppearance {
            SystemTheme.isDark = application.effectiveAppearance == .dark
            windows.values.forEach { $0.followSystemTheme() }
        }
        LoomStandardLibrary.reduceMotionSource = (
            current: { Platform.current.accessibility.reduceMotion },
            observe: { Platform.current.accessibility.observeDisplayOptions($0).cancel })
        SystemDisplay.follow(reduceTransparency: { Platform.current.accessibility.reduceTransparency },
                             observe: { Platform.current.accessibility.observeDisplayOptions($0).cancel })
    }

    static func readPlatformRows() {
        LoomView.readHostAccessibility = { ($0 as? PlatformAccessibilityNode).map(LoomHostAccessibility.init) }
    }

    static func dragBoard(named name: String) -> (name: String, write: ([String], DraggedContent?) -> Void) {
        #if os(macOS)
        return (name, { _, _ in })
        #else
        return (name, { files, content in
            let board = Platform.current.pasteboard(named: name)
            guard let content else {
                _ = board.writeFileURLs(files.map { URL(fileURLWithPath: $0) })
                return
            }
            let picture = content.picture.map { (type: PlatformPasteboardType($0.type), data: $0.data) }
            _ = board.declareTypes([picture?.type, content.text.map { _ in .string }].compactMap { $0 })
            if let picture, !picture.data.isEmpty { _ = board.setData(picture.data, forType: picture.type) }
            if let text = content.text, !text.isEmpty { _ = board.setString(text, forType: .string) }
        })
        #endif
    }

    static func installPlatform(followsSystem: Bool, identity: HostIdentity? = nil) {
        Screen.dragBoard = dragBoard(named: "Apple CFPasteboard drag")
        #if os(Linux)
        HostWebViews.makePane = { WebPane() }
        CameraRecording.makeLayer = { CameraLayer() }
        LinuxPlatform.speak = { Desktop.announce($0) }
        LinuxPlatform.install(app: identity?.id, icon: identity?.icon)
        running = LinuxPlatform.run
        #elseif os(Windows)
        HostWebViews.makePane = { WebPane() }
        CameraRecording.makeLayer = { CameraLayer() }
        WindowsPlatform.makeSharePreview = { CameraLayer().fitted() }
        WindowsPlatform.speak = { Desktop.announce($0) }
        if let identity { WindowsPlatform.install(app: identity.id, name: identity.name, program: identity.program, earlier: identity.earlierID, icon: identity.icon) } else { WindowsPlatform.install() }
        running = WindowsPlatform.run
        loom_host_attend { RunLoopAlarm.attend(WindowsPlatform.drain) }
        #endif
        willTerminate = Platform.current.application.notification(.willTerminate)
        if followsSystem { followSystem() }
        Screen.beep = { Platform.current.sounds.beep() }
        readPlatformRows()
        #if os(Linux)
        let copy = LinuxPlatform.copyThroughPasteboard()
        #elseif os(Windows)
        let copy: ((String) -> Bool)? = WindowsPlatform.copy
        #else
        let copy: ((String) -> Bool)? = nil
        #endif
        if let copy {
            Screen.copy = copy
            LoomTypesetEditor.pastesText = { Platform.current.pasteboard.string(forType: .string) }
            loom_host_on_paste { Desktop.pasted(plain: $0) }
        }
    }

    static func pasted(plain: Bool) {
        if Desktop.stage?.takesPaste(plain: plain) == true { return }
        if let screen = Desktop.screen, screen.editing {
            if let text = Platform.current.pasteboard.string(forType: .string) { screen.paste(text) }
        } else if let v = Screen.keys.firstIndex(of: "v") { key(0, UInt32(v), plain ? 19 : 18) }
    }
    #else
    static func installPlatform(followsSystem _: Bool, identity _: HostIdentity? = nil) {}
    #endif

    static func installSpeller(_ speller: LoomSpellingChecker) {
        (Screen.speller, LoomTypesetEditor.speller) = (speller, speller)
        speller.onChange = {
            LoomTypesetEditor.checkSpellingAgain()
            for window in windows.values { window.perform { loom_host_redraw() } }
        }
    }
}

#if LOOM_PLATFORM_SERVICES
extension LoomHostAccessibility {
    init(_ node: PlatformAccessibilityNode) {
        self.init()
        let commands = node.commands
        func run(_ command: PlatformAccessibilityCommand) -> (() -> Bool)? { commands.contains(command) ? { node.perform(command) } : nil }
        (role, label, value, help) = (node.role.rawValue, node.label, node.value, node.help)
        (isElement, isFocused, isSecure, isSelected, isEnabled) = (node.isElement, node.isFocused, node.isSecure, node.isSelected, node.isEnabled)
        (screenFrame, children) = (node.screenFrame, node.children ?? [])
        actions = node.actions?.map { ($0.name, $0.perform) } ?? []
        (press, showMenu, reveal) = (run(.press), run(.showMenu), run(.reveal))
        if commands.contains(.increment) || commands.contains(.decrement) { adjust = { node.perform($0 ? .increment : .decrement) } }
    }
}

extension DocumentPart: PlatformAccessibilityNode {
    public var role: PlatformAccessibilityRole {
        if node.link != nil { return .link }
        switch node.role {
        case .button: return .button
        case .checkBox, .toggle: return .checkBox
        case .radioButton: return .radioButton
        case .text: return .staticText
        case .link: return .link
        case .image: return .image
        case .slider: return .slider
        default: return .group
        }
    }

    public var label: String? { node.label }
    public var value: Any? { node.value.isEmpty ? nil : node.value }
    public var help: String? { node.help }
    public var isEnabled: Bool { node.enabled }
    public var parent: Any? { nil }
    public var children: [Any]? { links }
}
#endif
#endif

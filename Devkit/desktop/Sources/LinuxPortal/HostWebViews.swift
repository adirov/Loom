import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostWebViews: LinuxWebHost {
    public static var makePane: () -> HostWebPane? = { nil }
    private let helper: String
    let folder: String

    init(helper: String, folder: String) { (self.helper, self.folder) = (helper, folder) }

    static func installed(app: String? = nil, data: URL = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0],
                          environment: [String: String] = ProcessInfo.processInfo.environment, program: String? = Bundle.main.executablePath) -> HostWebViews? {
        let beside = program.map { URL(fileURLWithPath: $0).resolvingSymlinksInPath().deletingLastPathComponent().appendingPathComponent("loom-webkit").path }
        guard let helper = environment["LOOM_WEBKIT"] ?? beside, FileManager.default.isExecutableFile(atPath: helper) else { return nil }
        let folder = data.appendingPathComponent(app ?? "org.telegram.loom.desktop").appendingPathComponent("Web")
        let earlier = data.appendingPathComponent(HostLauncher.applicationID(HostLauncher.desktopFile(environment: environment))).appendingPathComponent("web")
        if app != nil, FileManager.default.fileExists(atPath: earlier.path), !FileManager.default.fileExists(atPath: folder.path) {
            try? FileManager.default.createDirectory(at: folder.deletingLastPathComponent(), withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            try? FileManager.default.moveItem(at: earlier, to: folder)
            try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        }
        return HostWebViews(helper: helper, folder: folder.path)
    }

    private(set) lazy var isAvailable = HostWebEngine.shared.start(helper)

    var views: PlatformWebViews { LinuxWebViews(host: self, deliver: HostMainQueue.async) }

    public func open(_ setup: PlatformWebViewSetup, client: LinuxWebPageClient) -> LinuxWebPage? {
        let engine = HostWebEngine.shared
        guard engine.start(helper) else { return nil }
        let page = HostWebPage(options(setup), scrolls: setup.scrollsVertically, pane: Self.makePane(), client: client)
        guard engine.owns(page) else {
            page.close()
            return nil
        }
        return page
    }

    func options(_ setup: PlatformWebViewSetup) -> [String: Any] {
        let store: String
        switch setup.store {
        case .shared: store = "shared"
        case .ephemeral: store = "private"
        case let .profile(id): store = id.uuidString.lowercased()
        }
        let message = (try? JSONSerialization.data(withJSONObject: setup.messageName, options: .fragmentsAllowed)).map { String(decoding: $0, as: UTF8.self) } ?? "\"\""
        return [
            "folder": folder, "store": store, "message": setup.messageName, "schemes": setup.loaders.keys.map { $0.lowercased() }.sorted(),
            "inspectable": setup.isInspectable, "transparent": setup.isTransparent,
            "scripts": [["source": HostPageKeys.script(channel: "window.webkit.messageHandlers[\(message)]"), "end": false, "main": false]]
                + setup.scripts.map { ["source": $0.source, "end": $0.time == .documentEnd, "main": $0.mainFrameOnly] },
        ]
    }

    public func clearCache() { if HostWebEngine.shared.start(helper) { HostWebEngine.shared.send("clear", ["folder": folder]) } }
}

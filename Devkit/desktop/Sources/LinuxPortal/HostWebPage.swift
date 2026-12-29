import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public struct HostWebOption {
    public let title: String
    public let command: String?
    public let isEnabled, isHeader, isChecked: Bool

    init(_ values: [String: Any]) {
        (title, command) = (values["title"] as? String ?? "", values["command"] as? String)
        isEnabled = values["enabled"] as? Bool ?? true
        isHeader = values["header"] as? Bool ?? false
        isChecked = values["checked"] as? Bool ?? false
    }
}

public struct HostWebField: Equatable {
    public let caret: CGRect
    public let fontSize: Double
    public let ink: [Double]
    public let paper: [Double]
    public let isSecret: Bool

    init(_ values: [String: Any]) {
        func number(_ name: String) -> Double { (values[name] as? NSNumber)?.doubleValue ?? 0 }
        func color(_ name: String, _ fallback: [Double]) -> [Double] {
            let text = values[name] as? String ?? "", parts = text.split { !"0123456789.".contains($0) }.compactMap { Double($0) }
            guard text.hasPrefix("rgb"), parts.count >= 3 else { return fallback }
            return parts.prefix(3).map { $0 / 255 } + [parts.count > 3 ? parts[3] : 1]
        }
        caret = CGRect(x: number("x"), y: number("y"), width: 1, height: number("height"))
        fontSize = number("size")
        ink = color("color", [0, 0, 0, 1])
        paper = color("fill", [1, 1, 1, 1])
        isSecret = values["secret"] as? Bool ?? false
    }
}

public protocol HostWebPane: PlatformHost {
    var page: HostWebPage? { get set }
    var pasteTitle: String { get }
    var isDark: Bool { get }
    func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void)
    func withdrawOptions()
    func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool
}

private final class HostWebHistoryItem: PlatformWebHistoryItem {
    let number: Int
    init(_ number: Int) { self.number = number }
}

public final class HostWebPage: LinuxWebPage {
    private static let step = 40.0
    private static let steps: [LinuxWebStage?] = [.started, .redirected, .committed, .finished, nil]

    public private(set) var picture: UInt32?
    public private(set) var cursor: UInt32 = 0
    public private(set) var field: HostWebField?
    public private(set) var composed = ""
    private(set) var id: UInt32 = 0
    let pane: HostWebPane?
    private weak var client: LinuxWebPageClient?
    private var items: (back: [HostWebHistoryItem], forward: [HostWebHistoryItem]) = ([], [])
    private var answers: [Int: (Result<Any?, PlatformWebScriptError>) -> Void] = [:]
    private var lastCall = 0
    private let scrolls: Bool
    private var place: (width: Int, height: Int, scale: Double, isDark: Bool)?
    private var scale = 1.0
    private var heldButton: UInt32?
    private var fillsScreen = false
    private var optionToken: UInt64 = 0
    private var denyPaste: (() -> Void)?
    private var offering = false
    private var ending = false
    private var ended = false
    private var awaitingNavigationStart = false
    private var loadAttempt: UInt64 = 0
    private let pasteText: () -> String
    private let releaseFocus: (UInt32) -> Void
    private let releaseHold: (UInt32) -> Void
    private lazy var keys = HostPageKeys { [weak self] in self?.pane?.pageOffersKey($0, modifiers: $1) ?? false }

    init(
        _ options: [String: Any],
        scrolls: Bool = true,
        pane: HostWebPane?,
        client: LinuxWebPageClient,
        pasteText: @escaping () -> String = { Platform.current.pasteboard.string(forType: .string) ?? "" },
        releaseFocus: @escaping (UInt32) -> Void = { loom_webkit_focus($0, nil) },
        releaseHold: @escaping (UInt32) -> Void = { loom_webkit_hold($0, false) }
    ) {
        (self.scrolls, self.pane, self.client) = (scrolls, pane, client)
        self.pasteText = pasteText
        (self.releaseFocus, self.releaseHold) = (releaseFocus, releaseHold)
        id = HostWebEngine.shared.open(self, options)
        pane?.page = self
    }

    @discardableResult
    func send(_ action: String, _ values: [String: Any] = [:]) -> Bool { HostWebEngine.shared.send(action, page: id, values) }

    public func show(in _: UInt32, area: CGRect, clip _: CGRect, under _: [CGRect] = [], isReachable _: Bool = true) {
        guard let pane, case let width = pane.bounds.width, width > 0 else { return }
        let next = (width: Int(area.width.rounded()), height: Int(area.height.rounded()), scale: Double(area.width / width), isDark: pane.isDark)
        guard place.map({ $0 != next }) ?? true, next.width > 0, next.height > 0 else { return }
        guard send("size", ["width": next.width, "height": next.height, "scale": next.scale, "dark": next.isDark]) else { return }
        place = next
        scale = next.scale
    }

    public func hide() {
        guard place != nil else { return }
        place = nil
        heldButton = nil
        send("hide")
    }

    public func sizeChanged() { client?.receive(.resized) }
    public func windowChanged() { client?.receive(.window(pane?.hostWindow)) }

    func draw() {
        let shown = picture ?? loom_image_create()
        picture = shown
        if loom_webkit_show(id, shown) { loom_host_redraw() }
        send("shown")
    }

    func receive(_ event: String, _ values: [String: Any]) {
        if event == "started" { (ended, awaitingNavigationStart) = (false, false) }
        guard !ended else { return }
        switch event {
        case "cursor": cursor = ["link": 1, "text": 2][values["shape"] as? String ?? ""] ?? 0
        case "field":
            field = (values["field"] as? [String: Any]).map(HostWebField.init)
            if field == nil { composed = "" }
            loom_host_redraw()
        case "options": offer(values)
        case "paste":
            let answer: (Any) -> Void = reply(values) { $0 }
            show([HostWebOption(["title": pane?.pasteTitle ?? ""])], over: nil, deny: { answer(false) }) { [pasteText] index in
                guard index == 0 else { return answer(false) }
                answer(pasteText())
            }
        case "copied": if let text = values["text"] as? String, LinuxPlatform.copyThroughPasteboard()?(text) != true { loom_host_copy(text) }
        case "answer": answer(values)
        case "fullscreen": fillsScreen = values["value"] as? Bool ?? false
        case "message" where keys.hears(values["body"] as? String ?? ""): break
        case "crashed": end()
        default:
            if awaitingNavigationStart, event == "progress" { return }
            if event == "history" { change(history: values) }
            if pane == nil || pane?.page === self {
                self.event(event, values).map { client?.receive($0) }
            } else if let question = values["question"] as? Int {
                send("answer", ["question": question, "value": false])
            }
        }
    }

    private func offer(_ values: [String: Any]) {
        let options = (values["entries"] as? [[String: Any]] ?? []).map(HostWebOption.init)
        guard !options.isEmpty else { dismissOptions(); return }
        func side(_ name: String) -> Double { ((values[name] as? NSNumber)?.doubleValue ?? 0) / scale }
        show(options, over: values["width"].map { _ in CGRect(x: side("x"), y: side("y"), width: side("width"), height: side("height")) }) { [weak self] index in
            let valid = index.flatMap { options.indices.contains($0) ? $0 : nil }
            self?.send("choose", valid.map { ["index": $0, "text": options[$0].command == "paste" ? Platform.current.pasteboard.string(forType: .string) ?? "" : ""] } ?? [:])
        }
    }

    private func invalidateOptions() {
        optionToken &+= 1
        let deny = denyPaste
        denyPaste = nil
        deny?()
    }

    private func withdrawOptions() {
        guard pane?.page === self else { return }
        pane?.withdrawOptions()
    }

    private func dismissOptions() {
        invalidateOptions()
        if offering {
            offering = false
            releaseHold(id)
        }
        withdrawOptions()
    }

    private func show(_ options: [HostWebOption], over area: CGRect?, deny: (() -> Void)? = nil, chosen: @escaping (Int?) -> Void) {
        guard id != 0, !ending, !ended, let pane, pane.page === self else { return chosen(nil) }
        invalidateOptions()
        let token = optionToken
        denyPaste = deny
        pane.withdrawOptions()
        guard optionToken == token else { return }
        guard pane.page === self else {
            denyPaste = nil
            dismissOptions()
            return chosen(nil)
        }
        offering = true
        loom_webkit_hold(id, true)
        pane.offer(options, over: area) { [weak self, id, releaseHold] index in
            guard let self, self.optionToken == token else { return }
            self.optionToken &+= 1
            self.denyPaste = nil
            self.offering = false
            releaseHold(id)
            chosen(self.pane?.page === self ? index : nil)
        }
    }

    public func compose(_ text: String) {
        composed = text
        loom_host_redraw()
    }

    public func commit(_ text: String, as action: String = "commit") {
        compose("")
        if !text.isEmpty { send(action, ["text": text]) }
    }

    public func mouse(_ kind: UInt32, at point: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) {
        let buttons: [UInt32] = [1, 3, 2, 8]
        if kind == 1 { heldButton = Int(button) < buttons.count ? buttons[Int(button)] : 1 }
        var values: [String: Any] = ["kind": Int(kind), "x": Double(point.x) * scale, "y": Double(point.y) * scale, "clicks": Int(clicks), "modifiers": Int(modifiers & 15)]
        values["button"] = Int(heldButton ?? 1)
        values["held"] = heldButton != nil
        send("pointer", values)
        if kind == 2 { heldButton = nil }
    }

    public func scroll(at point: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool {
        guard scrolls || dx != 0 else { return false }
        return send("wheel", ["x": Double(point.x) * scale, "y": Double(point.y) * scale, "dx": -dx * scale / Self.step, "dy": -dy * scale / Self.step, "modifiers": Int(modifiers & 15)])
    }

    public func focus(step: Int32 = 0) {
        loom_webkit_focus(id) { page, flags, name, text in
            HostWebEngine.shared.type(page, flags: flags, name: String(cString: name), text: String(cString: text))
        }
        send("focus", ["value": true])
        guard step != 0 else { return }
        for down in [true, false] { send("key", ["key": "tab", "text": "", "modifiers": step < 0 ? 1 : 0, "down": down]) }
    }

    public func unfocus() {
        loom_webkit_focus(id, nil)
        composed = ""
        heldButton = nil
        send("focus", ["value": false])
    }

    func key(_ name: String, text: String, flags: UInt32) {
        guard !ending, !ended else { return }
        let isDown = flags & 16 != 0, command: UInt32 = flags & 2 != 0 ? 16 : 0
        if isDown, !fillsScreen, composed.isEmpty, keys.takes(name, modifiers: flags & ~16 | command) { return }
        if isDown, text.isEmpty, name.count == 1, flags & 14 == 0 { return }
        if isDown, !text.isEmpty, !composed.isEmpty { compose("") }
        if flags & 15 == 2, ["c", "v", "x"].contains(name) {
            guard isDown else { return }
            if name != "v" { send("copy", ["cuts": name == "x"]) } else if !text.isEmpty { send("insert", ["text": text]) }
            return
        }
        send("key", ["key": name, "text": text, "modifiers": Int(flags & 15), "down": isDown])
    }

    func end() {
        guard !ending, !ended else { return }
        ending = true
        ended = true
        invalidateOptions()
        offering = false
        if id != 0 {
            releaseFocus(id)
            releaseHold(id)
        }
        (field, composed, fillsScreen, heldButton) = (nil, "", false, nil)
        withdrawOptions()
        ending = false
        failAnswers()
        client?.receive(.crashed)
    }

    public func close() {
        guard id != 0, !ending else { return }
        ending = true
        invalidateOptions()
        offering = false
        client = nil
        withdrawOptions()
        HostWebEngine.shared.close(id)
        id = 0
        if pane?.page === self {
            pane?.page = nil
            pane?.removeFromSuperview()
        }
        if let picture { loom_image_close(picture) }
        picture = nil
        failAnswers()
    }

    public var host: PlatformHost? { pane }
    public var history: (back: [PlatformWebHistoryItem], forward: [PlatformWebHistoryItem]) { (items.back, items.forward) }

    public func load(_ url: URL, prefersCache: Bool) { load(PlatformWebRequest(url, prefersCache: prefersCache)) }

    @discardableResult
    private func navigate(_ action: String, _ values: [String: Any] = [:]) -> Bool {
        awaitingNavigationStart = true
        if field != nil || !composed.isEmpty {
            field = nil
            compose("")
        }
        dismissOptions()
        let sent = send(action, values)
        if sent { ended = false }
        return sent
    }

    public func load(_ request: PlatformWebRequest) {
        loadAttempt &+= 1
        if !navigate("load", ["url": request.url.absoluteString, "cached": request.prefersCache, "referrer": request.referrer ?? ""]) {
            HostMainQueue.async { [weak self, loadAttempt] in
                guard let self, self.loadAttempt == loadAttempt else { return }
                self.end()
                if self.loadAttempt == loadAttempt { self.close() }
            }
        }
    }

    public func reload() { navigate("reload") }
    public func stop() { send("stop") }
    public func go(to item: PlatformWebHistoryItem) { if let item = item as? HostWebHistoryItem { navigate("go", ["item": item.number]) } }
    public func run(_ script: String, completion: @escaping (Any?) -> Void) { ask("run", ["script": script]) { completion((try? $0.get()) ?? nil) } }

    public func call(_ function: String, arguments: [String: Any], isolated: Bool, completion: @escaping (Result<Any?, PlatformWebScriptError>) -> Void) {
        ask("call", ["function": function, "arguments": arguments, "isolated": isolated], completion)
    }

    public func find(_ text: String, backwards: Bool, completion: @escaping (Bool) -> Void) {
        ask("find", ["text": text, "backwards": backwards]) { completion(((try? $0.get()) ?? nil) as? Bool ?? false) }
    }

    public func setBackground(_ color: PlatformColor) {
        let parts = color.components.map(Double.init)
        send("background", ["color": parts.count < 4 ? Array(repeating: parts.first ?? 0, count: 3) + [parts.last ?? 1] : Array(parts.prefix(4))])
    }

    private func ask(_ action: String, _ values: [String: Any], _ answer: @escaping (Result<Any?, PlatformWebScriptError>) -> Void) {
        guard !ending, !ended else {
            answer(.failure(PlatformWebScriptError("The page didn't answer.")))
            return
        }
        lastCall += 1
        answers[lastCall] = answer
        if !send(action, values.merging(["call": lastCall]) { $1 }) { answers.removeValue(forKey: lastCall)?(.failure(PlatformWebScriptError("The page didn't answer."))) }
    }

    private func answer(_ values: [String: Any]) {
        guard let call = values["call"] as? Int, let answer = answers.removeValue(forKey: call) else { return }
        if let error = values["error"] as? String { return answer(.failure(PlatformWebScriptError(error))) }
        answer(.success(values["value"].flatMap { $0 is NSNull ? nil : $0 }))
    }

    private func failAnswers() {
        let waiting = answers.values
        answers = [:]
        for answer in waiting { answer(.failure(PlatformWebScriptError("The page didn't answer."))) }
    }

    private func change(history values: [String: Any]) {
        let known = Dictionary((items.back + items.forward).map { ($0.number, $0) }, uniquingKeysWith: { first, _ in first })
        func list(_ name: String) -> [HostWebHistoryItem] { (values[name] as? [Int] ?? []).map { known[$0] ?? HostWebHistoryItem($0) } }
        items = (list("back"), list("forward"))
    }

    private func reply<Answer>(_ values: [String: Any], _ value: @escaping (Answer) -> Any) -> (Answer) -> Void {
        let question = values["question"] as? Int ?? 0, engine = HostWebEngine.shared, generation = engine.currentGeneration
        return { [weak self] in if engine.currentGeneration == generation { self?.send("answer", ["question": question, "value": value($0)]) } }
    }

    private func event(_ name: String, _ values: [String: Any]) -> LinuxWebEvent? {
        let text = values["text"] as? String ?? "", address = values["url"] as? String ?? ""
        if let step = Self.steps[Int(loom_webkit_stage(name))] { return .load(step) }
        switch name {
        case "address": return .address(address)
        case "decide": return .navigation(LinuxWebNavigation(url: address, isLink: values["link"] as? Bool ?? false, isNewWindow: values["window"] as? Bool ?? false), reply(values) { $0 })
        case "failed":
            let reasons: [String: PlatformWebLoadError] = ["cancelled": .cancelled, "interrupted": .interrupted, "hostNotFound": .hostNotFound, "fileNotFound": .fileNotFound]
            return .failed(reasons[values["reason"] as? String ?? ""] ?? .other)
        case "title": return .title(text)
        case "progress": return (values["value"] as? Double).map { .progress($0) }
        case "history": return .history
        case "message": return .message(body: values["body"], isMainFrame: values["main"] as? Bool ?? false, origin: values["origin"] as? String)
        case "window": return .newWindow(address)
        case "closed": return .closed
        case "alert":
            let answer: (Bool) -> Void = reply(values) { $0 }
            return .alert(text) { answer(true) }
        case "confirm": return .confirm(text, reply(values) { $0 })
        case "files": return .chooseFiles(multiple: values["multiple"] as? Bool ?? false, reply(values) { $0?.map(\.absoluteString) ?? [] })
        case "capture": return .capture((values["kind"] as? Int).flatMap(PlatformWebCapture.init) ?? .cameraAndMicrophone, reply(values) { $0 })
        case "resource":
            return .resource(address, reply(values) { response in
                response.map { ["status": $0.status, "headers": $0.headers, "body": $0.body.base64EncodedString()] as [String: Any] } ?? [:]
            })
        default: return nil
        }
    }
}

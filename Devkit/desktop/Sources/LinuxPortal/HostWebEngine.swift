import CLoomHost
import Foundation

final class HostWebEngine {
    static let shared = HostWebEngine()

    private let lock = NSCondition()
    private var pages: [UInt32: HostWebPage] = [:]
    private var lastPage: UInt32 = 0
    private var running = false
    private var starting = false
    private var generation: UInt64 = 0
    var startHelper: (String) -> Bool = { helper in
        return loom_webkit_start(helper, HostWebEngine.shared.currentGeneration) { generation, kind, page, text in
            HostWebEngine.shared.handleEvent(kind, page, String(cString: text), generation: generation)
        }
    }
    var sendCommand: (String) -> Bool = { loom_webkit_send($0) }
    var closeSheet: (UInt32) -> Void = { loom_webkit_close($0) }

    var currentGeneration: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return generation
    }

    var isRunning: Bool {
        lock.lock()
        defer { lock.unlock() }
        return running
    }

    var latest: HostWebPage? {
        lock.lock()
        defer { lock.unlock() }
        return pages[lastPage]
    }

    func owns(_ page: HostWebPage) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return running && pages[page.id] === page
    }

    func start(_ helper: String) -> Bool {
        lock.lock()
        while starting {
            lock.wait()
        }
        guard !running else {
            lock.unlock()
            return true
        }
        starting = true
        generation &+= 1
        let started = generation
        let starter = startHelper
        lock.unlock()
        let ok = starter(helper)
        lock.lock()
        if ok, generation == started {
            running = true
        } else if !ok, generation == started {
            running = false
            generation &+= 1
        }
        starting = false
        let active = running
        lock.broadcast()
        lock.unlock()
        return active
    }

    func open(_ page: HostWebPage, _ options: [String: Any]) -> UInt32 {
        lock.lock()
        lastPage += 1
        let id = lastPage
        pages[id] = page
        lock.unlock()
        loom_webkit_open(id)
        if !send("open", page: id, options) {
            lock.lock()
            if pages[id] === page {
                pages.removeValue(forKey: id)
            }
            lock.unlock()
            closeSheet(id)
        }
        return id
    }

    func close(_ page: UInt32) {
        lock.lock()
        let removed = pages.removeValue(forKey: page)
        lock.unlock()
        guard removed != nil else { return }
        send("close", page: page)
        closeSheet(page)
    }

    @discardableResult
    func send(_ action: String, page: UInt32 = 0, _ values: [String: Any] = [:]) -> Bool {
        var command = values
        command["do"] = action
        command["page"] = Int(page)
        guard isRunning, JSONSerialization.isValidJSONObject(command), let data = try? JSONSerialization.data(withJSONObject: command) else { return false }
        return sendCommand(String(decoding: data, as: UTF8.self))
    }

    func type(_ page: UInt32, flags: UInt32, name: String, text: String) {
        pageFor(page)?.key(name, text: text, flags: flags)
    }

    func handleEvent(_ kind: UInt32, _ page: UInt32, _ text: String) {
        handleEvent(kind, page, text, generation: currentGeneration)
    }

    func handleEvent(_ kind: UInt32, _ page: UInt32, _ text: String, generation eventGeneration: UInt64) {
        if kind >= 2 {
            lock.lock()
            guard generation == eventGeneration else {
                lock.unlock()
                return
            }
            running = false
            generation &+= 1
            let ended = Array(pages.values)
            pages = [:]
            lock.unlock()
            guard !ended.isEmpty else { return }
            HostMainQueue.async {
                for page in ended { page.end() }
            }
            return
        }
        HostMainQueue.async { [weak self] in
            self?.receive(kind, page, text, generation: eventGeneration)
        }
    }

    private func pageFor(_ id: UInt32) -> HostWebPage? {
        lock.lock()
        defer { lock.unlock() }
        return pages[id]
    }

    private func isCurrent(_ eventGeneration: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == eventGeneration
    }

    private func targetPage(_ id: UInt32, generation eventGeneration: UInt64) -> HostWebPage? {
        lock.lock()
        defer { lock.unlock() }
        guard generation == eventGeneration else { return nil }
        return pages[id]
    }

    private func receive(_ kind: UInt32, _ page: UInt32, _ text: String, generation eventGeneration: UInt64) {
        guard isCurrent(eventGeneration) else { return }
        switch kind {
        case 0:
            guard let event = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any], let name = event["event"] as? String, let id = event["page"] as? Int else { return }
            targetPage(UInt32(clamping: id), generation: eventGeneration)?.receive(name, event)
        case 1:
            targetPage(page, generation: eventGeneration)?.draw()
        default:
            break
        }
    }
}

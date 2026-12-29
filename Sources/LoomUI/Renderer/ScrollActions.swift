import CLoomBridge
import CLoomHost
import LoomCore
import LoomGeometry

final class ScrollActions {
    private weak var movingPage: LoomRustSession?
    private var requests: [LoomScrollRequest] = []

    func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        guard document.functions.contains(where: { LoomScrollRequest.actions[$0] != nil }) else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        for (name, parse) in LoomScrollRequest.actions where document.functions.contains(name) {
            result.implementAction(name) { [weak self] args, _ in
                guard let self, let request = parse(args) else { return }
                self.requests.append(request)
                loom_host_redraw()
            }
        }
        return result
    }

    var isIdle: Bool { requests.isEmpty }

    func cancel(_ scroll: Element, keyedOnly: Bool = false) {
        if let movingPage, let id = scroll.scrollInstance {
            movingPage.dirty = true
            _ = movingPage.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .bool(keyedOnly)], observing: true)
        }
    }

    func glide(_ scroll: Element, by step: CGFloat, animated: Bool, in screen: Screen) {
        let page = screen.runtime
        guard let id = scroll.scrollInstance, page.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .double(step), .bool(animated)], observing: true) != nil else { return }
        screen.painter.scrolled = (scroll, screen.clock.now)
        if animated { movingPage = page } else { _ = page.adoptFrames(page, placed: true) }
    }

    func turn(_ e: Element, _ action: Access.Action, toPercent percent: Double, in screen: Screen) {
        let target: Value
        switch action {
        case .increment: target = .string("increment")
        case .decrement: target = .string("decrement")
        case .edit where percent.isFinite: target = .double(percent)
        default: return
        }
        let page = screen.runtime
        guard let id = e.scrollInstance, page.request([.string("turnScrollBar"), .int(Int(truncatingIfNeeded: id)), target, .double(screen.clock.now)], observing: true) != nil else { return }
        screen.painter.scrolled = (e, screen.clock.now)
        movingPage = page
    }

    func submit(_ screen: Screen) {
        guard !requests.isEmpty, let page = screen.runtime.pageSession, let handle = page.handle else { return }
        let pending = requests
        requests.removeAll()
        screen.finishOpening()
        func jump(_ name: String, _ kind: UInt8, _ anchor: String, _ value: CGFloat, _ animated: Bool) -> Bool {
            let id = Array(name.utf8), key = Array(anchor.utf8)
            return loom_scroll_enqueue(handle.id, id, id.count, kind, key, key.count, value, animated, true).taken
        }
        for request in pending where request.enqueue(jump) { page.dirty = true }
    }

    #if !LOOM_NO_SWIFT_ENGINE
    var continues: Bool { movingPage?.dirty == false && isIdle }
    func update(_ screen: Screen, time: Double) -> Bool {
        guard movingPage != nil || !isIdle, let page = screen.runtime.pageSession else { return false }
        submit(screen)
        let owner = screen.glideOwner?.element?.scrollInstance.map { Value.int(Int(truncatingIfNeeded: $0)) }
        guard var reply = page.request([.string("advanceScrolls"), .double(time), .bool(screen.reducesMotion), owner ?? .null], observing: true),
              let moves = reply.byte(), let jumped = reply.byte(), page.adoptFrames(page, placed: true) else { movingPage = nil; return false }
        if jumped == 1 { screen.endGlide() }
        movingPage = moves == 1 ? page : nil
        return movingPage != nil
    }
    #endif
}

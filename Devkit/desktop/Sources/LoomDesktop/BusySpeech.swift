import CLoomHost
import LoomCore

struct BusySpeech {
    enum Word { case loading, done }

    static let delay = 0.25
    static let staysDone = 2.0

    private var announcement = LoomBusyAnnouncement()
    private var starts: (token: Int, time: Double)?
    private var ends: Double?
    private(set) var word: Word?
    private var frame: UInt32?

    var next: Double? { [starts?.time, ends].compactMap { $0 }.min() }

    mutating func follow(_ frame: UInt32) {
        if let last = self.frame, frame &- last > 1 { self = BusySpeech() }
        self.frame = frame
    }

    mutating func update(busy: Bool, generation: Int, isCovered: Bool, at time: Double) {
        switch announcement.update(busy: busy, generation: generation) {
        case let .schedule(token): starts = (token, time + Self.delay)
        case .done: (word, ends) = isCovered ? (nil, nil) : (.done, time + Self.staysDone)
        case .none: break
        }
        if !busy { starts = nil }
        if let (token, at) = starts, time >= at {
            starts = nil
            if announcement.beginSpeaking(token) { (word, ends) = (.loading, nil) }
        }
        if let end = ends, time >= end { (word, ends) = (nil, nil) }
    }
}

extension Screen {
    private func isCovered(readsSensitive: Bool) -> Bool {
        guard top.confirmation == nil else { return true }
        return sequence(first: self, next: \.parent).contains { screen in
            screen.hosting.map { host in
                sequence(first: host.element, next: \.parent).contains { $0.style.hidden || $0.style.accessibilityRole == "none" || $0.style.accessibilityRole == "sensitive" && !readsSensitive }
            } ?? false
        }
    }

    func busyNodes(at time: Double, frame: UInt32 = loom_access_frame(), readsSensitive: Bool = loom_access_screen_reader()) -> (nodes: [Access.Node], next: Double?) {
        var nodes: [Access.Node] = [], next: Double?
        for screen in documents where screen.runtime.hasBusy && !sequence(first: screen, next: \.parent).contains(where: \.isOutsideAccess) {
            screen.busySpeech.follow(frame)
            let busy = screen.runtime.hasBeenBusy && LoomBusyAnnouncement.containsBusy(screen.runtime.root)
            screen.busySpeech.update(busy: busy, generation: screen.runtime.busyGeneration, isCovered: screen.isCovered(readsSensitive: readsSensitive), at: time)
            next = [next, screen.busySpeech.next].compactMap { $0 }.min()
            guard let word = screen.busySpeech.word else { continue }
            let strings = screen.environment.strings
            let label = word == .loading ? strings["VoiceOver.Common.Loading"] ?? "Loading" : strings["VoiceOver.Common.Done"] ?? "Done"
            nodes.append(Access.Node(element: screen.runtime.root, screen: screen, part: .max, role: .text, label: label, speaks: true))
        }
        return (nodes, next)
    }
}

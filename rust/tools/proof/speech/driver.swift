struct Element {
    struct Style { let hidden = false, busy = false }
    let style = Style(), children: [Element] = []
}

struct Runtime { let root = Element() }
final class Screen { let runtime = Runtime() }

enum Access {
    enum Role { case text }

    struct Node {
        let part: UInt32, label: String
        init(element _: Element, screen _: Screen, part: UInt32, role _: Role, label: String, speaks _: Bool) { (self.part, self.label) = (part, label) }
    }
}

var state: UInt64 = 4622
func next(_ limit: Int) -> Int {
    state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
    return Int((state >> 33) % UInt64(limit))
}
func moment(_ time: Double?) -> String { time.map { "\($0)" } ?? "-" }

let screen = Screen()
for _ in 0..<20 {
    print("page")
    var busy = BusySpeech(), told = Announcements(), time = 0.0, frame = UInt32.max - 5, isBusy = false, isCovered = false
    for _ in 0..<30 {
        time += [0.0, 0.0625, 0.125, 0.25, 0.5, 2.0][next(6)]
        frame &+= next(12) == 0 ? 2 : UInt32(next(2))
        if next(3) == 0 { isBusy.toggle() }
        if next(5) == 0 { isCovered.toggle() }
        busy.follow(frame)
        busy.update(busy: isBusy, generation: next(3), isCovered: isCovered, at: time)
        let added = (0..<[0, 0, 0, 1, 1, 9][next(6)]).map { _ in ["", "Ann", "Ben", "Cleo"][next(4)] }
        let cleared = next(20) == 0
        if cleared { told.clear() }
        added.forEach { told.add($0) }
        let nodes = told.nodes(at: time, on: screen)
        let lines = nodes.nodes.map { "\(UInt32.max - $0.part):\($0.label)" }.joined(separator: " ")
        print("\(time)|\(frame)|\(isBusy ? 1 : 0)\(isCovered ? 1 : 0)\(cleared ? 1 : 0)|\(added.map { $0 + ";" }.joined())|\(busy.word?.rawValue ?? "-")|\(moment(busy.next))|\(lines)|\(moment(nodes.next))")
    }
}

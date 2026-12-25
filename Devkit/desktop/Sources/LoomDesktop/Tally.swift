#if LOOM_CAPTURE
import Foundation
import LoomCore

enum Tally {
    static var counts: [String: Int] = [:]
    static var out = ""
    static let path = ProcessInfo.processInfo.environment["LOOM_TALLY"]

    static func add(_ name: @autoclosure () -> String, _ n: @autoclosure () -> Int = 1) { if path != nil { counts[name(), default: 0] += n() } }

    private static var open: [String] = []
    private static var costs: [String: UInt64] = [:]
    private static var ticked: UInt64 = 0

    private static func charge() {
        let now = ThreadClock.now
        if let name = open.last { costs[name, default: 0] += now &- ticked }
        ticked = now
    }

    static func cost<T>(_ name: String, _ work: () throws -> T) rethrows -> T {
        guard path != nil else { return try work() }
        charge()
        open.append(name)
        defer {
            charge()
            open.removeLast()
        }
        add("n.\(name)")
        return try work()
    }

    static var widths: [ObjectIdentifier: [CGFloat]] = [:]
    static func measured(_ e: Element, _ width: CGFloat) { if path != nil { widths[ObjectIdentifier(e), default: []].append(width) } }

    static func flush(_ root: Element, _ size: CGSize, _ turn: Int) {
        guard let path else { return }
        extent(root, size)
        let all = widths.values
        counts["m.calls"] = all.reduce(0) { $0 + $1.count }
        counts["m.texts"] = all.count
        counts["m.widths"] = all.reduce(0) { $0 + Set($1).count }
        for list in all where list.count > 1 { counts["m.times\(list.count)", default: 0] += 1 }
        if all.count > 20 { for list in all.prefix(12) { out += "   widths \(list)\n" } }
        widths.removeAll()
        for (name, ticks) in costs { counts["us.\(name)"] = Int(ticks / 1000) }
        costs.removeAll()
        out += "\(turn) " + counts.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " ") + "\n"
        counts.removeAll()
        if turn % 10 == 0 || turn < 400 { try? out.write(toFile: path, atomically: false, encoding: .utf8) }
    }

    static func extent(_ root: Element, _ size: CGSize) {
        func walk(_ e: Element, _ x: Double, _ y: Double, _ clip: CGRect, _ list: String) {
            if e.style.hidden { return }
            let clear = e.kind.isTransparent
            let left = clear ? x : x + Double(e.frame.minX), top = clear ? y : y + Double(e.frame.minY)
            let frame = CGRect(x: left, y: top, width: Double(e.frame.width), height: Double(e.frame.height))
            var clip = clip, list = list, inX = left, inY = top
            if !clear {
                let side = frame.intersects(clip) || frame.width == 0 || frame.height == 0 ? "in" : "out"
                add("el.\(side)")
                if e.kind == .text {
                    add("text.\(list).\(side)")
                    add("chars.\(list).\(side)", e.style.text.count)
                }
                if e.parent?.kind == .forEach || e.layoutParent?.kind == .list { add("row.\(list).\(side)") }
            }
            if e.kind.isScroll {
                list = e.style.id
                clip = clip.intersection(frame)
                inX -= Double(e.scrollOffset.x)
                inY -= Double(e.scrollOffset.y)
            }
            for child in e.children { walk(child, inX, inY, clip, list) }
        }
        walk(root, 0, 0, CGRect(origin: .zero, size: size), "root")
    }
}
#endif

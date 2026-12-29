import CLoomBridge
import LoomCore
import Foundation

struct LoomTokenTitles<Raster> {
    private struct Entry {
        let raster: Raster
        let fittingWidth: CGFloat?
        let scale: CGFloat
    }

    private var entries: [String: Entry] = [:]

    var count: Int { entries.count }

    func raster(of title: String, scale: CGFloat) -> Raster? {
        entries[title].flatMap { $0.scale == scale ? $0.raster : nil }
    }

    mutating func store(_ raster: Raster, of title: String, fittingWidth: CGFloat?, scale: CGFloat) {
        entries[title] = Entry(raster: raster, fittingWidth: fittingWidth, scale: scale)
    }

    mutating func forget(_ title: String) { entries[title] = nil }

    mutating func removeAll() { entries.removeAll() }

    mutating func keep(_ title: String, from previous: LoomTokenTitles, width: CGFloat, scale: CGFloat, drawnAt drawnScale: CGFloat) -> Bool {
        guard entries[title] == nil, let index = previous.entries.index(forKey: title) else { return false }
        let (key, entry) = previous.entries[index]
        guard let minimum = entry.fittingWidth, minimum <= width, entry.scale == scale, drawnScale == scale,
              key.utf8.elementsEqual(title.utf8) else { return false }
        entries[title] = entry
        return true
    }
}

struct LoomTokenRemoval: Equatable {
    let tokens: [LoomInputToken]
    let removed: Set<Int64>
    let selected: Int?
    let unusedTitles: Set<String>

    init?(of ids: [Int64], from tokens: [LoomInputToken], selected: Int?, sharesTitles: Bool) {
        let removed = Set(ids)
        var left: [LoomInputToken] = [], titles: Set<String> = []
        for token in tokens {
            if removed.contains(token.id) { titles.insert(token.title) } else { left.append(token) }
        }
        guard left.count < tokens.count else { return nil }
        if sharesTitles { titles.subtract(left.lazy.map(\.title)) }
        self.tokens = left
        self.removed = removed
        self.selected = selected.flatMap { left.firstIndex(of: tokens[$0]) }
        unusedTitles = titles
    }
}

struct LoomTokenArrangement: Equatable {
    let order: [Int]
    let renamed: [Int]
    let selected: Int?

    init(from tokens: [LoomInputToken], to list: [LoomInputToken], selected: Int?) {
        let places = Dictionary(uniqueKeysWithValues: tokens.enumerated().map { ($1.id, $0) })
        let order = list.compactMap { places[$0.id] }
        self.order = order
        renamed = zip(order, list).enumerated().compactMap { index, pair in tokens[pair.0].title != pair.1.title ? index : nil }
        self.selected = selected.flatMap { order.firstIndex(of: $0) }
    }
}

struct LoomTokenHeight {
    private var applied: CGFloat?

    mutating func apply(_ content: CGFloat, animated: Bool = false) -> (height: CGFloat, isFirst: Bool, animate: Bool, notify: Bool)? {
        let resize = loom_token_resize(content, Double(applied ?? 0), applied == nil, animated)
        guard resize.changed else { return nil }
        applied = CGFloat(resize.height)
        return (CGFloat(resize.height), resize.first, resize.animate, resize.notify)
    }
}

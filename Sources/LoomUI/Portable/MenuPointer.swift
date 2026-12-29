enum LoomMenuPointer {
    static func openingPressTarget<Level>(dragged: Bool, levels: [Level], contains: (Level) -> Bool,
                                          row: (Level) -> Int?) -> (Level, Int)? {
        guard dragged, let level = levels.last(where: contains), let row = row(level) else { return nil }
        return (level, row)
    }
}

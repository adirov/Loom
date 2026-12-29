enum LoomChildDocumentChanges {
    enum Change { case added, removed, replaced }

    static func compare<T: AnyObject>(_ old: [String: T], _ new: [String: T]) -> [String: Change] {
        var changes: [String: Change] = [:]
        for (name, previous) in old where previous !== new[name] { changes[name] = new[name] == nil ? .removed : .replaced }
        for name in new.keys where old[name] == nil { changes[name] = .added }
        return changes
    }
}

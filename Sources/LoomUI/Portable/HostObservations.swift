import Foundation

final class LoomHostObservations {
    private var tokens: [Notification.Name: NSObjectProtocol] = [:]

    func watch(_ name: Notification.Name, of object: AnyObject?, _ action: @escaping () -> Void) {
        stop(name)
        tokens[name] = NotificationCenter.default.observe(name, of: object, action)
    }

    func stop(_ name: Notification.Name) {
        if let token = tokens.removeValue(forKey: name) { NotificationCenter.default.removeObserver(token) }
    }

    func stopAll() {
        for token in tokens.values { NotificationCenter.default.removeObserver(token) }
        tokens = [:]
    }

    deinit { stopAll() }
}

extension NotificationCenter {
    @_spi(LoomDesktop) public func observe(_ name: Notification.Name, of object: AnyObject?, _ action: @escaping () -> Void) -> NSObjectProtocol {
        #if canImport(ObjectiveC)
        return addObserver(forName: name, object: object, queue: nil) { _ in action() }
        #elseif compiler(>=6.4)
        let isAny = object == nil
        return addObserver(forName: name, object: object, queue: nil) { [weak object] _ in
            if isAny || object != nil { action() }
        }
        #else
        // Foundation before Swift 6.4 off Apple systems keeps the object of an observer alive
        let isAny = object == nil
        return addObserver(forName: name, object: nil, queue: nil) { [weak object] note in
            if isAny || object.map({ $0 === note.object as AnyObject }) == true { action() }
        }
        #endif
    }
}

import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

final class HostFprintBus: FprintBus {
    private static let lock = NSLock()
    private static var connected: HostFprintBus?

    private let lock = NSLock()
    private var texts: [UInt32: [String]] = [:]
    private let replies = HostReplies<[String]?>()
    private var lastSteps: [String: UInt32] = [:]
    private let statuses = HostEventObservers<(devices: Set<String>, result: String, isDone: Bool)>()
    private let losses = HostObservers()

    private let send: (UInt32, String, String) -> Bool

    init(send: @escaping (UInt32, String, String) -> Bool = { loom_fprint_call($0, $1, $2) }) {
        self.send = send
    }

    static func connect() -> HostFprintBus? {
        lock.withLock {
            if let connected { return connected }
            let bus = HostFprintBus()
            connected = bus
            guard loom_fprint_connect({ kind, id, code, text in
                HostFprintBus.connected?.receive(kind, id: id, code: code, text: String(cString: text))
            }) else {
                connected = nil
                return nil
            }
            return bus
        }
    }

    func defaultDevice(reply: @escaping (String?) -> Void) { call("GetDefaultDevice") { reply($0?.first) } }
    func enrolledFingers(device: String, reply: @escaping ([String]) -> Void) { call("ListEnrolledFingers", device) { reply($0 ?? []) } }
    func claim(device: String, reply: @escaping (Bool) -> Void) { call("Claim", device) { reply($0 != nil) } }
    func startVerification(device: String, reply: @escaping (Bool) -> Void) { call("VerifyStart", device) { reply($0 != nil) } }
    func stopVerification(device: String, reply: @escaping () -> Void) { call("VerifyStop", device) { _ in reply() } }
    func release(device: String, reply: @escaping () -> Void) { call("Release", device) { _ in reply() } }

    func onStatus(device: String, _ handler: @escaping (String, Bool) -> Void) -> PlatformObservation {
        statuses.add { if $0.devices.contains(device) { handler($0.result, $0.isDone) } }
    }

    func onServiceLoss(_ handler: @escaping () -> Void) -> PlatformObservation {
        losses.add(handler)
    }

    private func call(_ member: String, _ device: String = "", reply: @escaping ([String]?) -> Void) {
        let id = replies.add(reply)
        let tracksStep = member != "ListEnrolledFingers"
        let previous = tracksStep ? lock.withLock {
            let previous = lastSteps[device]
            lastSteps[device] = id
            return previous
        } : nil
        if !send(id, member, device) {
            if tracksStep {
                lock.withLock {
                    if lastSteps[device] == id {
                        lastSteps[device] = previous
                    }
                }
            }
            replies.answer(id, nil)
        }
    }

    func receive(_ kind: UInt32, id: UInt32, code: UInt32, text: String) {
        switch kind {
        case 1:
            lock.withLock { texts[id, default: []].append(text) }
        case 2:
            let texts = lock.withLock { self.texts.removeValue(forKey: id) ?? [] }
            replies.answer(id, code == 1 ? texts : nil)
        case 3:
            statuses.notify((lock.withLock { Set(lastSteps.filter { $0.value == id }.keys) }, text, code == 1))
        default:
            lock.withLock {
                texts.removeAll()
                lastSteps.removeAll()
            }
            losses.notify()
        }
    }
}

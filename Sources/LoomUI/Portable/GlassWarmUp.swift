import Foundation
import LoomCore

final class LoomGlassWarmUp {
    typealias Target = (registryID: UInt64, prepare: (Int) -> ((Data) -> Bool)?)

    static let shared = LoomGlassWarmUp()

    private let lock = NSLock()
    private var warmed = Set<UInt64>()

    func start(target: @escaping () -> Target?, completion: ((Bool) -> Void)? = nil) {
        DispatchQueue.global(qos: .userInitiated).async {
            let encoded = self.encode(target())
            completion?(encoded)
        }
    }

    private func claim(_ registryID: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return warmed.insert(registryID).inserted
    }

    private func encode(_ target: Target?) -> Bool {
        guard let target, claim(target.registryID), let warm = target.prepare(GlassProgramWarmup.side),
              let bytes = GlassProgramWarmup.encoded() else { return false }
        return warm(Data(bytes))
    }
}

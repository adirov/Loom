import Foundation
import LoomUI

enum LoomScreenWorkers {
    static let limit = 6
    static let stackSize = 64 << 20

    static var available: Int { min(limit, max(1, ProcessInfo.processInfo.activeProcessorCount)) }

    static func map<Item, Output>(_ items: [Item], workers: Int = available, _ transform: (Item) -> Output) -> [Output] {
        let helpers = min(workers, items.count) - 1
        guard helpers > 0 else { return items.map { item in autoreleasepool { transform(item) } } }
        return withoutActuallyEscaping(transform) { transform in
            let work = Work(items, transform)
            let running = DispatchGroup()
            for number in 1...helpers {
                running.enter()
                let thread = Thread {
                    work.run()
                    running.leave()
                }
                thread.name = "loom.screens \(number)"
                thread.stackSize = stackSize
                thread.qualityOfService = .userInitiated
                thread.start()
            }
            work.run()
            running.wait()
            return work.finish()
        }
    }

    private final class Work<Item, Output> {
        private let items: [Item]
        private var transform: ((Item) -> Output)?
        private let lock = NSLock()
        private var next = 0
        private var finished: [Output?]

        init(_ items: [Item], _ transform: @escaping (Item) -> Output) {
            self.items = items
            self.transform = transform
            finished = Array(repeating: nil, count: items.count)
        }

        func run() {
            while autoreleasepool(invoking: runNext) {}
        }

        func finish() -> [Output] {
            lock.lock()
            defer { lock.unlock() }
            transform = nil
            return finished.compactMap { $0 }
        }

        private func runNext() -> Bool {
            guard let (index, transform, item) = takeNext() else { return false }
            let output = transform(item)
            lock.lock()
            defer { lock.unlock() }
            finished[index] = output
            return true
        }

        private func takeNext() -> (Int, (Item) -> Output, Item)? {
            lock.lock()
            defer { lock.unlock() }
            guard next < items.count, let transform else { return nil }
            next += 1
            return (next - 1, transform, items[next - 1])
        }
    }
}

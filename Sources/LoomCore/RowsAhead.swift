import Foundation

final class LoomRowsAhead {
    private final class Packet { var bytes: [UInt8] = [], shapes: [LoomShape] = [], count = 0 }

    private let rows: [Value], step: Int, packets = (0 ..< 8).map { _ in Packet() }, change = NSCondition()
    private var claimed = 1, packed = 1, taken = 1, isPacking = false

    init?(_ rows: [Value], after first: Int) {
        guard first > 0, rows.count > 4 * first else { return nil }
        (self.rows, step) = (rows, first)
        change.withLock { packMore() }
    }

    func take(_ range: Range<Int>, _ body: ([UInt8], Int) -> Void) -> Bool {
        let index = range.lowerBound / step
        guard range == index * step ..< min((index + 1) * step, rows.count) else { return false }
        let isPacked = change.withLock { () -> Bool? in
            guard index == taken else { return nil }
            guard claimed > index else {
                (claimed, packed, taken) = (index + 1, index + 1, index + 1)
                packMore()
                return false
            }
            while packed <= index { change.wait() }
            return true
        }
        guard isPacked == true else { return false }
        let packet = packets[index % packets.count]
        body(packet.bytes, packet.count)
        change.withLock {
            taken = index + 1
            packMore()
        }
        return true
    }

    private func packMore() {
        guard !isPacking, claimed - taken <= packets.count / 2, claimed * step < rows.count else { return }
        isPacking = true
        DispatchQueue.global(qos: .userInteractive).async { while self.packNext() {} }
    }

    private func packNext() -> Bool {
        let next = change.withLock { () -> Int? in
            isPacking = claimed - taken < packets.count && claimed * step < rows.count
            guard isPacking else { return nil }
            claimed += 1
            return claimed - 1
        }
        guard let next else { return false }
        let packet = packets[next % packets.count], start = next * step
        packet.count = LoomRustPacket.encodeChunk(rows, range: start ..< min(start + step, rows.count), into: &packet.bytes, shapes: &packet.shapes)
        change.withLock {
            packed = next + 1
            change.signal()
        }
        return true
    }
}

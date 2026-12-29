#if !os(Android)
import CLoomBridge
import Dispatch
import LoomCore

final class LoomReels<Picture>: @unchecked Sendable {
    struct Shown {
        var element: UInt64 = 0
        var pictures: [Picture] = []
        var numbers: [UInt64] = []
        var passes = 0, piece = 0, number = 0, length = 0
        var seconds = 0.0, step = 0.0, elapsed = 0.0
        var isTintable = false, isHeldBack = false
        var events: [Value] = []

        func time(of position: Int) -> Double {
            Double(position / length) * seconds + Double(position % length) * step
        }
    }

    private struct Tint: Hashable {
        let number: UInt64
        let color: String
    }

    private let make: (LoomFrameBytes, Int, Int, Int) -> [Picture]?
    private let working = DispatchQueue(label: "loom.frames", qos: .userInitiated)
    private var pictures: [UInt64: Picture] = [:]
    private var tints: [Tint: Picture] = [:]
    private var wanted: [UInt64: Set<Tint>] = [:]
    private var tinting = false
    var tintedCount: Int { tints.count }

    private func retainTints(_ keys: Set<Tint>, for element: UInt64) {
        if wanted[element] == keys || keys.isEmpty && wanted[element] == nil { return }
        let old = wanted.removeValue(forKey: element)
        if !keys.isEmpty { wanted[element] = keys }
        if let old {
            for key in old.subtracting(keys) where !wanted.values.contains(where: { $0.contains(key) }) {
                tints[key] = nil
            }
        }
    }
    private var waiting: [ObjectIdentifier: () -> Void] = [:]
    private var elements: UInt64 = 0
    private var isPumping = false

    var held: Int { pictures.count }

    init(make: @escaping (LoomFrameBytes, Int, Int, Int) -> [Picture]?) { self.make = make }

    func element() -> UInt64 {
        elements += 1
        return elements
    }

    func forget(_ element: UInt64) {
        retainTints([], for: element)
        loom_reel_forget(element)
        release()
        if !waiting.isEmpty { DispatchQueue.main.async { [self] in answered() } }
    }

    func wait(_ waiter: AnyObject, _ again: @escaping () -> Void) { waiting[ObjectIdentifier(waiter)] = again }

    func show(_ element: UInt64, name: String, width: Int, height: Int, isShown: Bool, isReduced: Bool) -> Shown {
        var shown = Shown(element: element)
        defer {
            if shown.pictures.isEmpty || !shown.isTintable || !name.split(separator: ":").contains("tint") {
                retainTints([], for: element)
            }
        }
        guard let width = UInt32(exactly: width), let height = UInt32(exactly: height), width > 0, height > 0 else { return shown }
        var numbers = [UInt64](repeating: 0, count: 1024)
        let bytes = Array(name.utf8)
        let reel = loom_reel_show(element, bytes, bytes.count, width, height, isShown, isReduced, &numbers, numbers.count)
        release()
        numbers.removeLast(numbers.count - Int(reel.count))
        let found = numbers.compactMap { pictures[$0] }
        if !found.isEmpty, found.count == numbers.count {
            (shown.pictures, shown.numbers) = (found, numbers)
        }
        (shown.passes, shown.piece, shown.number) = (Int(reel.passes), Int(reel.piece), Int(reel.number))
        shown.length = Int(reel.length)
        (shown.seconds, shown.step, shown.elapsed) = (reel.seconds, reel.step, reel.elapsed)
        shown.isTintable = reel.flags & 1 != 0
        shown.isHeldBack = reel.flags & 16 != 0
        if reel.flags & 2 != 0 { shown.events.append(LoomMediaPlaybackEvent.loaded(frames: Int(reel.total))) }
        if reel.flags & 4 != 0 { shown.events.append(LoomMediaPlaybackEvent.ended(frame: Int(reel.end_frame))) }
        if reel.flags & 8 != 0 { shown.events.append(LoomMediaPlaybackEvent.failed()) }
        return shown
    }

    func coloured(_ shown: Shown, _ color: String, _ colour: @escaping (Picture) -> Picture?) -> [Picture]? {
        let keys = shown.numbers.map { Tint(number: $0, color: color) }
        retainTints(Set(keys), for: shown.element)
        let found = keys.compactMap { tints[$0] }
        if found.count == keys.count { return found }
        guard !tinting else { return nil }
        var unique: Set<Tint> = []
        let missing = zip(keys, shown.pictures).filter { tints[$0.0] == nil && unique.insert($0.0).inserted }
        guard !missing.isEmpty else { return nil }
        tinting = true
        working.async {
            let made = missing.map { ($0.0, colour($0.1) ?? $0.1) }
            DispatchQueue.main.async { [self] in
                tinting = false
                for (key, picture) in made where pictures[key.number] != nil && wanted.values.contains(where: { $0.contains(key) }) {
                    tints[key] = picture
                }
                answered()
            }
        }
        return nil
    }

    func pump() {
        release()
        guard let source = LoomFrames.source, !isPumping else { return }
        isPumping = true
        defer { isPumping = false }
        var key = [UInt8](repeating: 0, count: 4096)
        while true {
            let ask = loom_reel_take_ask(&key, key.count)
            guard ask.kind != 0 else { return }
            let name = String(decoding: key.prefix(Int(ask.key_length)), as: UTF8.self)
            switch ask.kind {
            case 1: open(name, from: source)
            case 2: frames(name, ask, from: source)
            default: source.close(name)
            }
        }
    }

    private func release() {
        var released = [UInt64](repeating: 0, count: 256)
        var gone: Set<UInt64> = []
        while true {
            let count = Int(loom_reel_released(&released, released.count))
            for number in released.prefix(count) {
                pictures[number] = nil
                gone.insert(number)
            }
            if count < released.count { break }
        }
        if !gone.isEmpty, !tints.isEmpty { tints = tints.filter { !gone.contains($0.key.number) } }
    }

    private func answered() {
        let again = waiting.values
        waiting = [:]
        for call in again { call() }
        pump()
    }

    private func open(_ key: String, from source: LoomFrameSource) {
        source.open(key) { info in
            DispatchQueue.main.async { [self] in
                let bytes = Array(key.utf8)
                loom_reel_opened(bytes, bytes.count, UInt32(clamping: info?.width ?? 0), UInt32(clamping: info?.height ?? 0),
                                 .init(clamping: info?.frames ?? 0), UInt32(clamping: info?.rate ?? 0), info?.tintable ?? false)
                answered()
            }
        }
    }

    private func frames(_ key: String, _ ask: LoomReelAsk, from source: LoomFrameSource) {
        let request = ask.request, width = Int(ask.width), height = Int(ask.height), count = Int(ask.count)
        source.frames(key, first: Int(ask.first), count: count, step: Int(ask.step), width: width, height: height) { [self] frames in
            working.async { [self] in
                let made = frames.flatMap { make($0, width, height, count) }
                DispatchQueue.main.async { [self] in
                    var numbers = [UInt64](repeating: 0, count: count)
                    if let frames, let made, loom_reel_delivered(request, .init(clamping: frames.rowBytes), frames.data, frames.data.count, &numbers, numbers.count) {
                        for (number, picture) in zip(numbers, made) where number != 0 { pictures[number] = picture }
                    } else {
                        loom_reel_failed(request)
                    }
                    answered()
                }
            }
        }
    }
}
#endif

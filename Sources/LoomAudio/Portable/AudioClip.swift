import CLoomBridge
import Foundation
import LoomAudioPayload
import LoomBridge
import LoomCore

public final class LoomAudioClip {
    static let outputRate = 48000.0

    enum Storage {
        case floats([Float])
        case pcm(LoomAudioPCM)
        case kept(LoomBridgeObject)
    }

    public let name: String, channels: Int, sourceFrames: Int, sourceRate: Int
    private(set) var storage: Storage
    private weak var copy: LoomBridgeObject?
    private var smallCopy: LoomBridgeObject?
    private var waiting: [(LoomAudioClip?) -> Void] = []

    public var frames: Int { Int((Double(sourceFrames) * Self.outputRate / Double(sourceRate)).rounded()) }
    public var duration: Double { Double(sourceFrames) / Double(sourceRate) }

    public var byteCost: Int {
        switch storage {
        case let .pcm(pcm): return pcm.byteCount
        case .floats, .kept: return sourceFrames * channels * 4
        }
    }

    public var ownedByteCost: Int {
        if case .pcm = storage { return 0 }
        return byteCost
    }

    public var referencedByteCost: Int { byteCost - ownedByteCost }

    init(name: String, samples: [Float], channels: Int, sourceRate: Int) {
        self.name = name
        self.channels = channels
        self.sourceFrames = samples.count / channels
        self.sourceRate = sourceRate
        self.storage = .floats(samples)
    }

    init(name: String, pcm: LoomAudioPCM) {
        self.name = name
        self.channels = pcm.channels
        self.sourceFrames = pcm.frames
        self.sourceRate = pcm.sampleRate
        self.storage = .pcm(pcm)
    }

    init(name: String, kept: LoomBridgeObject, channels: Int, frames: Int) {
        self.name = name
        self.channels = channels
        self.sourceFrames = frames
        self.sourceRate = Int(Self.outputRate)
        self.storage = .kept(kept)
    }

    public convenience init(name: String, payload: LoomAudioPayload) throws {
        let (sampleCount, overflow) = payload.frames.multipliedReportingOverflow(by: payload.channels)
        guard (1...2).contains(payload.channels), payload.frames > 0, payload.frames <= Int(UInt32.max), payload.sampleRate > 0,
              !overflow, payload.samples.count == sampleCount,
              Double(payload.frames) * Self.outputRate / Double(payload.sampleRate) <= Double(UInt32.max - 4096) else {
            throw LoomAudioPayloadError.badFormat
        }
        self.init(name: name, samples: payload.samples, channels: payload.channels, sourceRate: payload.sampleRate)
    }

    public convenience init(name: String, file: Data, limits: LoomAudioLimits) throws {
        try self.init(name: name, payload: LoomAudioPayload.decodeFile(file, limits: limits))
    }

    public convenience init(name: String, data: Data, limits: LoomAudioLimits) throws {
        let pcm = try LoomAudioPayload.pcm(data, limits: limits)
        guard (1...2).contains(pcm.channels) else { throw LoomAudioPayloadError.badFormat }
        self.init(name: name, pcm: pcm)
    }

    public static func mono(name: String, samples: [Float]) -> LoomAudioClip {
        LoomAudioClip(name: name, samples: samples.isEmpty ? [0] : samples, channels: 1, sourceRate: Int(outputRate))
    }

    func read(channel: Int, from frame: Int, count: Int, into output: inout [Float], at offset: Int) {
        guard channel >= 0, channel < channels, frame >= 0, count > 0, frame <= sourceFrames - count,
              offset >= 0, offset <= output.count - count else { return }
        switch storage {
        case let .floats(samples):
            let base = channel * sourceFrames + frame
            output.replaceSubrange(offset..<(offset + count), with: samples[base..<(base + count)])
        case let .pcm(pcm):
            pcm.read(channel: channel, from: frame, count: count, into: &output, at: offset)
        case let .kept(clip):
            var part = [Float](repeating: 0, count: count)
            withExtendedLifetime(clip) { _ = loom_mixer_clip_read(clip.id, UInt32(channel), frame, &part, count) }
            output.replaceSubrange(offset..<(offset + count), with: part)
        }
    }

    func mixed() -> LoomBridgeObject? {
        if case let .kept(clip) = storage { return clip }
        guard let made = copy ?? makeCopy() else { return nil }
        if case .floats = storage { storage = .kept(made) }
        if byteCost <= LoomAudioLibrary.syncBuildBytes { smallCopy = made }
        copy = made
        return made
    }

    func ready(_ completion: @escaping (LoomAudioClip?) -> Void) {
        guard case .pcm = storage, copy == nil, byteCost > LoomAudioLibrary.syncBuildBytes else { return completion(self) }
        waiting.append(completion)
        guard waiting.count == 1 else { return }
        LoomAudioLibrary.buildQueue.async {
            let made = self.makeCopy()
            LoomAudioTimers.shared.main {
                let calls = self.waiting
                (self.copy, self.waiting) = (made, [])
                withExtendedLifetime(made) { for call in calls { call(self) } }
            }
        }
    }

    private func makeCopy() -> LoomBridgeObject? {
        let answer = loom_mixer_clip(UInt32(channels), UInt32(clamping: sourceRate), sourceFrames)
        guard let made = try? LoomBridgeObject(answer) else { return nil }
        var part = [Float](repeating: 0, count: min(sourceFrames, 1 << 14))
        for channel in 0..<channels {
            for start in stride(from: 0, to: sourceFrames, by: part.count) {
                let count = min(part.count, sourceFrames - start)
                read(channel: channel, from: start, count: count, into: &part, at: 0)
                _ = loom_mixer_clip_add(made.id, part, count)
            }
        }
        return made
    }

    public func samples(channel: Int) -> [Float] {
        var out = [Float](repeating: 0, count: sourceFrames)
        read(channel: channel, from: 0, count: sourceFrames, into: &out, at: 0)
        return out
    }
}

public enum LoomAudioLibrary {
    struct Key: Hashable {
        let scope: String
        let name: String
    }

    private static var registered: [String: LoomAudioClip] = [:], registeredPayloads: [String: Data] = [:]
    private static var cache: [Key: LoomAudioClip] = [:], order: [Key] = []
    private static var cachedBytes = 0, referencedBytes = 0
    private static var scopeHolds: [String: Int] = [:]
    static let maxCachedBytes = 24 << 20, maxReferencedBytes = 128 << 20, syncBuildBytes = 384 << 10
    static let persistentScopes: Set<String> = ["builtin", "app"]
    private static var pending: [Key: [(LoomAudioClip?) -> Void]] = [:]
    static let buildQueue = DispatchQueue(label: "loom.audio.build", qos: .userInitiated)

    public static func limits(for trust: LoomTrust) -> LoomAudioLimits {
        switch trust {
        case .untrusted: return .untrusted
        case .user: return .plugin
        case .app: return .standard
        }
    }

    public static func register(name: String, clip: LoomAudioClip) {
        registered[name] = clip
    }

    public static func registerPayload(name: String, data: Data) {
        registeredPayloads[name] = data
        registered[name] = nil
    }

    public static func unregister(name: String) {
        registered[name] = nil
        registeredPayloads[name] = nil
    }

    public static func registeredClip(_ name: String) -> LoomAudioClip? {
        if let c = registered[name] { return c }
        guard let data = registeredPayloads[name], let clip = try? LoomAudioClip(name: name, data: data, limits: .standard) else { return nil }
        registered[name] = clip
        return clip
    }

    public static var cachedByteCount: Int { cachedBytes }

    public static var cachedReferencedByteCount: Int { referencedBytes }

    public static var cachedClipCount: Int { cache.count }

    public static func clearCache() {
        cache.removeAll()
        order.removeAll()
        cachedBytes = 0
        referencedBytes = 0
    }

    public static func hold(scope: String) {
        scopeHolds[scope, default: 0] += 1
    }

    public static func release(scope: String) {
        guard let n = scopeHolds[scope] else { return }
        if n > 1 {
            scopeHolds[scope] = n - 1
            return
        }
        scopeHolds[scope] = nil
        evict(scope: scope)
    }

    public static func evict(scope: String) {
        guard cache.keys.contains(where: { $0.scope == scope }) else { return }
        order.removeAll { $0.scope == scope }
        for key in Array(cache.keys) where key.scope == scope {
            if let removed = cache.removeValue(forKey: key) { forget(removed) }
        }
    }

    static func cached(scope: String, name: String) -> LoomAudioClip? {
        cache[Key(scope: scope, name: name)]
    }

    static func load(scope: String, name: String, data: Data, limits: LoomAudioLimits, completion: @escaping (LoomAudioClip?) -> Void) {
        build(scope: scope, name: name, make: { try? LoomAudioClip(name: name, data: data, limits: limits) },
              async: data.count > syncBuildBytes, completion: completion)
    }

    static func build(scope: String, name: String, make: @escaping () -> LoomAudioClip?, async: Bool, completion: @escaping (LoomAudioClip?) -> Void) {
        let key = Key(scope: scope, name: name)
        if let c = cache[key] {
            completion(c)
            return
        }
        if !async {
            let clip = make()
            if let clip { store(key, clip) }
            completion(clip)
            return
        }
        if pending[key] != nil {
            pending[key]!.append(completion)
            return
        }
        pending[key] = [completion]
        buildQueue.async {
            let clip = make()
            #if LOOM_PORTABLE
            let mixed = clip?.mixed()
            #else
            let mixed: LoomBridgeObject? = nil
            #endif
            LoomAudioTimers.shared.main {
                if let clip { store(key, clip) }
                let waiting = pending.removeValue(forKey: key) ?? []
                withExtendedLifetime(mixed) { for w in waiting { w(clip) } }
            }
        }
    }

    private static func forget(_ clip: LoomAudioClip) {
        cachedBytes = max(0, cachedBytes - clip.ownedByteCost)
        referencedBytes = max(0, referencedBytes - clip.referencedByteCost)
    }

    private static func store(_ key: Key, _ clip: LoomAudioClip) {
        guard persistentScopes.contains(key.scope) || scopeHolds[key.scope] != nil else { return }
        let owned = clip.ownedByteCost, referenced = clip.referencedByteCost
        guard owned <= maxCachedBytes, referenced <= maxReferencedBytes else { return }
        while cachedBytes + owned > maxCachedBytes || referencedBytes + referenced > maxReferencedBytes, !order.isEmpty {
            let old = order.removeFirst()
            if let removed = cache.removeValue(forKey: old) { forget(removed) }
        }
        if let replaced = cache[key] {
            forget(replaced)
            order.removeAll { $0 == key }
        }
        cache[key] = clip
        order.append(key)
        cachedBytes += owned
        referencedBytes += referenced
    }
}

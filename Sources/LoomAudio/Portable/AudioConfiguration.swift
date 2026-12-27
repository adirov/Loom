import LoomCore

struct LoomAudioTrustLimits: Equatable {
    let voices: Int
    let volume: Float
    let emitters: Int
    let allowsMusic: Bool

    init(_ trust: LoomTrust) {
        switch trust {
        case .untrusted: (voices, volume, emitters, allowsMusic) = (4, 0.5, 8, false)
        case .user: (voices, volume, emitters, allowsMusic) = (16, 1, 64, true)
        case .app: (voices, volume, emitters, allowsMusic) = (32, 1, 256, true)
        }
    }
}

struct LoomAudioVolumes: Equatable {
    private(set) var master: Float = 1, music: Float = 1, effects: Float = 1

    init() {}

    init(_ record: LoomRecord?) {
        func volume(_ key: String) -> Float { clamp(record?[key]?.asFiniteFloat ?? 1, 0, 1) }
        master = volume("volume")
        music = volume("musicVolume")
        effects = volume("effectsVolume")
    }

    mutating func set(_ bus: String, to volume: Float) -> Bool {
        let volume = clamp(volume, 0, 1)
        switch bus {
        case "master": master = volume
        case "music": music = volume
        case "effects": effects = volume
        default: return false
        }
        return true
    }

    func scaled(by other: LoomAudioVolumes) -> LoomAudioVolumes {
        var scaled = self
        scaled.master *= other.master
        scaled.music *= other.music
        scaled.effects *= other.effects
        return scaled
    }
}

struct LoomAudioConfiguration: Equatable {
    let volumes: LoomAudioVolumes
    let voices: Int
    let range: Float?
    let rolloff: Float
    let hrtf: Bool
    let paused: Bool
    let listener: String
    let music: String?
    let loopMusic: Bool
    let crossfade: Double

    init(_ value: Value, limits: LoomAudioTrustLimits) {
        let record: LoomRecord? = { if case let .record(record) = value { return record }; return nil }()
        func number(_ key: String) -> Float? { record?[key]?.asFiniteFloat }
        let maxVoices = Float(limits.voices)
        volumes = LoomAudioVolumes(record)
        voices = Int(max(1, min(maxVoices, number("voices") ?? maxVoices)))
        range = number("range").map { max(0, $0) }
        rolloff = clamp(number("rolloff") ?? 1, 0, 8)
        hrtf = record?["spatial"]?.asString == "hrtf"
        paused = record?["paused"]?.isTruthy ?? false
        listener = record?["listener"]?.asString ?? ""
        music = record?["music"].map { $0.asString ?? "" }
        loopMusic = record?["loopMusic"].map { $0.isTruthy } ?? true
        crossfade = Double(clamp(number("crossfade") ?? 1, 0, 30))
    }
}

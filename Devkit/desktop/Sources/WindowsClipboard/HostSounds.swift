#if os(Windows) && LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import LoomAudioPayload
import PlatformServices
import PlatformWindows

final class HostSounds: WindowsSoundHost {
    private static let names = ["Glass": "Windows Notify System Generic"]
    private let media: URL

    init(media: URL = URL(fileURLWithPath: ProcessInfo.processInfo.environment["SystemRoot"] ?? "C:\\Windows").appendingPathComponent("Media")) {
        self.media = media
    }

    func isAudible(_ output: PlatformSoundOutput) -> Bool { output == .system || loom_sound_audible() }

    func beep() { loom_sound_beep() }

    func playSystemSound(fileURL: URL) -> Bool { makeSound(fileURL: fileURL, byReference: true)?.play() ?? false }

    func makeSound(named name: String) -> WindowsSoundPlayback? {
        guard name.rangeOfCharacter(from: CharacterSet(charactersIn: "\\/:")) == nil else { return nil }
        return makeSound(fileURL: media.appendingPathComponent((Self.names[name] ?? name) + ".wav"), byReference: true)
    }

    func makeSound(fileURL: URL, byReference: Bool) -> WindowsSoundPlayback? { read(fileURL).flatMap(makeSound(data:)) }

    func makeRepeatingSound(fileURL: URL, repeats: Int) -> WindowsSoundPlayback? {
        read(fileURL).flatMap { $0.isEmpty ? nil : HostSound($0, repeats: Int32(clamping: repeats)) }
    }

    private func read(_ fileURL: URL) -> Data? {
        guard let size = try? fileURL.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= WindowsFeedback.defaultMaxSoundDataBytes else { return nil }
        return try? Data(contentsOf: fileURL)
    }

    func makeSound(data: Data) -> WindowsSoundPlayback? { data.isEmpty ? nil : HostSound(data) }
}

extension HostSounds: WindowsCursorHost {
    func applyCursor(_ resource: WindowsCursorResource) {}
    func setCursorVisible(_ visible: Bool) { loom_cursor_visible(visible) }
}

final class HostSound: WindowsSoundPlayback {
    private let data: Data
    private let repeats: Int32
    private var id: UInt32 = 0
    var isDecodedHere: Bool { loom_sound_holds(id) }
    var volume: Float = 1 {
        didSet { loom_sound_volume(id, volume) }
    }

    init(_ data: Data, repeats: Int32 = 0) {
        self.data = data
        self.repeats = repeats
    }

    func play() -> Bool {
        loom_sound_stop(id)
        id = loom_sound_open(volume)
        guard id != 0 else { return false }
        DecodedSounds.shared.load(data, repeating: repeats != 0, isWanted: { [id] in loom_sound_holds(id) }) { [data, repeats, id] sound in
            if let sound {
                loom_start_samples(id, sound.samples, sound.samples.count, UInt32(sound.channels), UInt32(sound.sampleRate), repeats)
            } else if repeats != 0 {
                loom_sound_stop(id)
            } else {
                loom_start_bytes(id, [UInt8](data), data.count)
            }
        }
        return true
    }

    func stop() -> Bool {
        defer { id = 0 }
        loom_sound_stop(id)
        return id != 0
    }
}
#endif

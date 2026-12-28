import CLoomBridge
import Foundation
import LoomBridge

extension LoomAudioPayload {
    public static func decodeFile(_ data: Data, limits: LoomAudioLimits) throws -> LoomAudioPayload {
        try decodeFile(data, limits: limits, waveOnly: false)
    }

    public static func decodeWave(_ data: Data, limits: LoomAudioLimits) throws -> LoomAudioPayload {
        try decodeFile(data, limits: limits, waveOnly: true)
    }

    private static func decodeFile(_ data: Data, limits: LoomAudioLimits, waveOnly: Bool) throws -> LoomAudioPayload {
        guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
        let bounds = LoomAudioBounds(max_file_bytes: Int64(limits.maxFileBytes), max_seconds: limits.maxSeconds,
                                     max_payload_bytes: Int64(limits.maxPayloadBytes), min_sample_rate: Int64(limits.minSampleRate),
                                     max_sample_rate: Int64(limits.maxSampleRate), max_channels: Int64(limits.maxChannels))
        let result = loom_audio_decode_file([UInt8](data), data.count, bounds, waveOnly)
        guard result.error == 0, let kept = try? LoomBridgeObject(result.samples) else {
            throw LoomAudioPayloadError(rawValue: result.error) ?? .badFormat
        }
        let rate = Int(result.rate), channels = Int(result.channels), count = result.samples.length
        guard rate >= limits.minSampleRate, rate <= limits.maxSampleRate, channels > 0, channels <= limits.maxChannels,
              count > 0, count % channels == 0 else { throw LoomAudioPayloadError.badFormat }
        guard limits.maxPayloadBytes >= headerSize, count <= (limits.maxPayloadBytes - headerSize) / 4,
              count / channels <= limits.maxFrames(sampleRate: rate) else { throw LoomAudioPayloadError.limitExceeded }
        var samples = [Float](repeating: 0, count: count)
        guard kept.use({ loom_audio_copy_samples($0, &samples, count) }) else { throw LoomAudioPayloadError.badSamples }
        return LoomAudioPayload(sampleRate: rate, channels: channels, frames: count / channels, samples: samples)
    }
}

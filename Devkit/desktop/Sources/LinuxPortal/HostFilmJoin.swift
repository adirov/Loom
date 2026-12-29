import Foundation
import PlatformServices

final class HostFilmJoin {
    private static let smallestBitRate = 1_000_000.0
    private static let sound = PlatformAACEncoderConfiguration(outputSampleRate: 48_000, outputChannels: 1, bitRate: 96_000)

    private let editing: PlatformMediaEditing
    private let output: URL
    private let lock = NSLock()
    private var isCancelled = false
    private var isFinished = false
    private var export: PlatformCancellable?

    private init(_ editing: PlatformMediaEditing, _ output: URL) { (self.editing, self.output) = (editing, output) }

    static func start(_ editing: PlatformMediaEditing, _ paths: [String], range: Range<Double>?, to path: String, completion: @escaping (Double?) -> Void) -> PlatformObservation {
        let join = HostFilmJoin(editing, URL(fileURLWithPath: path))
        DispatchQueue.global(qos: .userInitiated).async { join.run(paths.map { URL(fileURLWithPath: $0) }, range, completion) }
        return PlatformBlockObservation(join.cancel)
    }

    private func cancel() {
        lock.withLock {
            isCancelled = true
            return export
        }?.cancel()
    }

    private func run(_ parts: [URL], _ range: Range<Double>?, _ completion: @escaping (Double?) -> Void) {
        guard !lock.withLock({ isCancelled }), !FileManager.default.fileExists(atPath: output.path) else { return completion(nil) }
        if parts.count == 1, range == nil { return completion(copy(parts[0])) }
        guard let (whole, bitRate) = join(parts), let film = range.map({ cut(whole, $0) }) ?? whole else { return completion(nil) }
        let writing = editing.transcode(film, to: output, videoBitRate: bitRate, audio: Self.sound) { [self] isWritten in
            lock.withLock {
                self.isFinished = true
                self.export = nil
            }
            completion(isWritten ? editing.inspect(url: output)?.duration : nil)
        }
        let isLate = lock.withLock {
            guard !isFinished else { return false }
            if isCancelled { return true }
            export = writing
            return false
        }
        if isLate { writing.cancel() }
    }

    private func copy(_ part: URL) -> Double? {
        guard let film = editing.inspect(url: part), film.hasVideo else { return nil }
        do {
            try FileManager.default.copyItem(at: part, to: output)
            return film.duration
        } catch {
            try? FileManager.default.removeItem(at: output)
            return nil
        }
    }

    private func join(_ parts: [URL]) -> (film: PlatformVideoComposition, bitRate: Int)? {
        let builder = editing.makeCompositionBuilder()
        var length = 0.0, bytes = 0.0, tracks: (picture: Int32?, sound: Int32?) = (nil, nil)
        for part in parts {
            guard let picture = builder.insertVideo(from: part, range: nil, at: length, intoTrack: tracks.picture, preserveTransform: true) else { return nil }
            let sound = builder.insertAudio(from: part, range: picture.timeRange, at: length, intoTrack: tracks.sound)
            tracks = (picture.trackID, sound ?? tracks.sound)
            length += picture.timeRange.duration
            bytes += (try? part.resourceValues(forKeys: [.fileSizeKey]))?.fileSize.map(Double.init) ?? 0
        }
        guard length > 0 else { return nil }
        return (builder.build(), Int(max(Self.smallestBitRate, bytes * 8 / length)))
    }

    private func cut(_ film: PlatformVideoComposition, _ range: Range<Double>) -> PlatformVideoComposition? {
        let builder = editing.makeCompositionBuilder(), range = PlatformMediaRange(start: range.lowerBound, end: range.upperBound)
        guard builder.insertVideo(from: film, range: range, at: 0, intoTrack: nil, preserveTransform: true) != nil else { return nil }
        _ = builder.insertAudio(from: film, range: range, at: 0, intoTrack: nil)
        return builder.build()
    }
}

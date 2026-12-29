import Foundation
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostFilmJoinTests: XCTestCase {
    private final class State<Value> {
        private let lock = NSLock()
        private var stored: Value

        init(_ value: Value) { stored = value }

        func get() -> Value { lock.withLock { stored } }
        func set(_ value: Value) { lock.withLock { stored = value } }
        func update<Result>(_ body: (inout Value) -> Result) -> Result { lock.withLock { body(&stored) } }
    }

    private final class FakeCancellable: PlatformCancellable {
        private let lock = NSLock()
        private var cancels = 0
        private let onCancel: () -> Void
        private let onDeinit: () -> Void

        init(onCancel: @escaping () -> Void = {}, onDeinit: @escaping () -> Void = {}) {
            self.onCancel = onCancel
            self.onDeinit = onDeinit
        }

        deinit { onDeinit() }

        var cancelCount: Int { lock.withLock { cancels } }

        func cancel() {
            lock.withLock { cancels += 1 }
            onCancel()
        }
    }

    private final class FakeComposition: PlatformVideoComposition {
        let duration: Double
        let renderSize: CGSize
        let hasAudio: Bool

        init(duration: Double = 2.5, renderSize: CGSize = CGSize(width: 240, height: 240), hasAudio: Bool = true) {
            self.duration = duration
            self.renderSize = renderSize
            self.hasAudio = hasAudio
        }

        func withAudioVolumes(muted: Bool, trackVolumes: [Int32: Float]) -> PlatformVideoComposition { self }
    }

    private final class FakeCompositionBuilder: PlatformVideoCompositionBuilder {
        private var duration = 0.0

        func insertVideo(from source: PlatformMediaSource, range: PlatformMediaRange?, at destination: Double, intoTrack trackID: Int32?, preserveTransform: Bool) -> PlatformMediaTrackInfo? {
            let length = range?.duration ?? 1.25
            duration = max(duration, destination + length)
            return PlatformMediaTrackInfo(trackID: trackID ?? 1, preferredTransform: .identity, naturalSize: CGSize(width: 240, height: 240), timeRange: PlatformMediaRange(start: 0, duration: length))
        }

        func insertAudio(from source: PlatformMediaSource, range: PlatformMediaRange?, at destination: Double, intoTrack trackID: Int32?) -> Int32? {
            trackID ?? 2
        }

        func insertAllAudio(from source: PlatformMediaSource, range: PlatformMediaRange?, at destination: Double) -> [Int32] {
            [2]
        }

        func applyPictureFilter(renderSize: CGSize?, frameDuration: (value: Int64, timescale: Int32)?, renderer: PlatformPictureRenderer?, _ render: @escaping (PlatformPicture, Double) -> PlatformPicture) {}

        func applyCustomCompositor(renderSize: CGSize, frameDuration: (value: Int64, timescale: Int32), instructions: [(range: PlatformMediaRange, trackIDs: [Int32], render: (Double, (Int32) -> PlatformPicture?) -> PlatformPicture?)]) {}

        func build() -> PlatformVideoComposition { FakeComposition(duration: duration) }
    }

    private final class FakeMediaEditing: PlatformMediaEditing {
        var inspectedDuration: Double? = 2.5
        var onTranscode: (@escaping (Bool) -> Void) -> PlatformCancellable = { _ in FakeCancellable() }

        func makeCompositionPlayer() -> PlatformMediaPlayer? { nil }
        func trimmedVideo(url: URL, start: Double, end: Double, includeAudio: Bool) -> PlatformVideoComposition? { nil }
        func makeSampleReader(for composition: PlatformVideoComposition, audioChannels: Int) -> PlatformMediaSampleReader? { nil }
        func passthrough(_ composition: PlatformVideoComposition, to url: URL, completion: @escaping (URL?) -> Void) -> PlatformCancellable { FakeCancellable() }

        func transcode(_ composition: PlatformVideoComposition, to url: URL, videoBitRate: Int, audio: PlatformAACEncoderConfiguration, completion: @escaping (Bool) -> Void) -> PlatformCancellable {
            onTranscode(completion)
        }

        func inspect(url: URL) -> PlatformMediaInfo? {
            inspectedDuration.map { PlatformMediaInfo(duration: $0, videoDuration: $0, hasVideo: true, hasAudio: true, audioDuration: $0) }
        }

        func frame(of source: PlatformMediaSource, at seconds: Double, maximumSize: CGSize, tolerance: Double) -> PlatformImage? { nil }
        func readMonoPCM16(url: URL, sampleRate: Int, handler: (_ bytes: [UInt8], _ timestampSeconds: Double) -> Void) {}
        func writeStillVideo(image: PlatformImage, size: CGSize, duration: Double, fps: Int32, to url: URL, completion: @escaping (Bool) -> Void) -> PlatformCancellable { FakeCancellable() }
        func writeMovie(frames count: Int, size: CGSize, to url: URL, isCancelled: () -> Bool, frame: (Int) -> PlatformMovieFrame?) -> PlatformMovieResult { .failed }
        func makeCompositionBuilder() -> PlatformVideoCompositionBuilder { FakeCompositionBuilder() }

        func makePictureComposition(of source: PlatformMediaSource, renderSize: CGSize?, frameDuration: (value: Int64, timescale: Int32)?, renderer: PlatformPictureRenderer?, _ render: @escaping (PlatformPicture, Double) -> PlatformPicture) -> PlatformVideoComposition {
            FakeComposition()
        }

        func export(_ source: PlatformMediaSource, to url: URL, fileType: PlatformMediaExportFileType, timeRange: PlatformMediaRange?, optimizeForNetwork: Bool, completion: @escaping (Bool) -> Void) -> PlatformCancellable { FakeCancellable() }
        func generateThumbnails(of source: PlatformMediaSource, size: CGSize, times: [Double], reply: @escaping (_ index: Int, _ time: Double, _ image: PlatformImage?) -> Void) -> PlatformCancellable { FakeCancellable() }
    }

    private var folder = URL(fileURLWithPath: "/")

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("loom-host-film-join-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private var parts: [String] {
        [folder.appendingPathComponent("a.mp4").path, folder.appendingPathComponent("b.mp4").path]
    }

    private var output: String {
        folder.appendingPathComponent("out.mp4").path
    }

    func testSynchronousCompletionReleasesWritingWithoutCancelling() {
        let editing = FakeMediaEditing()
        let done = expectation(description: "done")
        let released = expectation(description: "released")
        let cancels = State(0)
        let result = State<Double?>(nil)

        editing.onTranscode = { completion in
            let writing = FakeCancellable(
                onCancel: { cancels.update { $0 += 1 } },
                onDeinit: { released.fulfill() }
            )
            completion(true)
            return writing
        }

        let observation = HostFilmJoin.start(editing, parts, range: nil, to: output) { duration in
            result.set(duration)
            done.fulfill()
        }
        withExtendedLifetime(observation) {
            wait(for: [done, released], timeout: 5.0)
        }

        XCTAssertEqual(result.get(), 2.5)
        XCTAssertEqual(cancels.get(), 0)
    }

    func testCancelInsideSynchronousCompletionDoesNotCancelWriting() {
        let editing = FakeMediaEditing()
        let ready = DispatchSemaphore(value: 0)
        let done = expectation(description: "done")
        let released = expectation(description: "released")
        let cancels = State(0)
        let result = State<Double?>(nil)
        let handle = State<PlatformObservation?>(nil)

        editing.onTranscode = { completion in
            ready.wait()
            let writing = FakeCancellable(
                onCancel: { cancels.update { $0 += 1 } },
                onDeinit: { released.fulfill() }
            )
            completion(true)
            return writing
        }

        let observation = HostFilmJoin.start(editing, parts, range: nil, to: output) { duration in
            result.set(duration)
            handle.get()?.cancel()
            done.fulfill()
        }
        handle.set(observation)
        ready.signal()

        withExtendedLifetime(observation) {
            wait(for: [done, released], timeout: 5.0)
        }

        XCTAssertEqual(result.get(), 2.5)
        XCTAssertEqual(cancels.get(), 0)
    }

    func testCancelAfterSynchronousCompletionDoesNotCancelWriting() {
        let editing = FakeMediaEditing()
        let done = expectation(description: "done")
        let released = expectation(description: "released")
        let cancels = State(0)
        let result = State<Double?>(nil)

        editing.onTranscode = { completion in
            let writing = FakeCancellable(
                onCancel: { cancels.update { $0 += 1 } },
                onDeinit: { released.fulfill() }
            )
            completion(true)
            return writing
        }

        let observation = HostFilmJoin.start(editing, parts, range: nil, to: output) { duration in
            result.set(duration)
            done.fulfill()
        }
        withExtendedLifetime(observation) {
            wait(for: [done, released], timeout: 5.0)
            observation.cancel()
        }

        XCTAssertEqual(result.get(), 2.5)
        XCTAssertEqual(cancels.get(), 0)
    }

    func testCancelBeforeAsyncTranscodeReturnsCancelsAndReleasesWriting() {
        let editing = FakeMediaEditing()
        let ready = DispatchSemaphore(value: 0)
        let cancelled = expectation(description: "cancelled")
        let released = expectation(description: "released")
        let done = expectation(description: "done")
        let cancels = State(0)
        let result = State<Double?>(nil)
        let handle = State<PlatformObservation?>(nil)
        let pending = State<((Bool) -> Void)?>(nil)

        editing.onTranscode = { completion in
            ready.wait()
            pending.set(completion)
            let writing = FakeCancellable(
                onCancel: {
                    cancels.update { $0 += 1 }
                    cancelled.fulfill()
                },
                onDeinit: { released.fulfill() }
            )
            handle.get()?.cancel()
            return writing
        }

        let observation = HostFilmJoin.start(editing, parts, range: nil, to: output) { duration in
            result.set(duration)
            done.fulfill()
        }
        handle.set(observation)
        ready.signal()

        withExtendedLifetime(observation) {
            wait(for: [cancelled, released], timeout: 5.0)
            pending.get()?(false)
            wait(for: [done], timeout: 5.0)
        }

        XCTAssertNil(result.get())
        XCTAssertEqual(cancels.get(), 1)
    }

    func testCancelDuringAsyncTranscodeCancelsAndReleasesWriting() {
        let editing = FakeMediaEditing()
        let started = expectation(description: "started")
        let cancelled = expectation(description: "cancelled")
        let released = expectation(description: "released")
        let done = expectation(description: "done")
        let cancels = State(0)
        let result = State<Double?>(nil)
        let pending = State<((Bool) -> Void)?>(nil)

        editing.onTranscode = { completion in
            pending.set(completion)
            let writing = FakeCancellable(
                onCancel: {
                    cancels.update { $0 += 1 }
                    cancelled.fulfill()
                },
                onDeinit: { released.fulfill() }
            )
            started.fulfill()
            return writing
        }

        let observation = HostFilmJoin.start(editing, parts, range: nil, to: output) { duration in
            result.set(duration)
            done.fulfill()
        }
        withExtendedLifetime(observation) {
            wait(for: [started], timeout: 5.0)
            observation.cancel()
            wait(for: [cancelled], timeout: 5.0)
            pending.get()?(false)
            wait(for: [done, released], timeout: 5.0)
        }

        XCTAssertNil(result.get())
        XCTAssertEqual(cancels.get(), 1)
    }
}

import Foundation
import LoomAudioPayload
import XCTest
@testable import LinuxPortal

final class HostSoundsTests: XCTestCase {
    private final class Recorder {
        private let lock = NSLock()
        private var nextID: UInt32 = 0
        var opened: [Float] = []
        var started: [(UInt32, [UInt8], Int32)] = []
        var volumeCalls: [(UInt32, Float)] = []
        var stopped: [UInt32] = []
        var decodeCount = 0
        var queued: [() -> Void] = []

        func calls(
            onOpen: ((UInt32) -> Void)? = nil,
            onDecode: ((Data) -> [UInt8]?)? = nil
        ) -> HostSound.Calls {
            HostSound.Calls(
                open: { volume in
                    let id = self.lock.withLock {
                        self.nextID += 1
                        self.opened.append(volume)
                        return self.nextID
                    }
                    onOpen?(id)
                    return id
                },
                start: { id, bytes, repeats in
                    self.lock.withLock { self.started.append((id, bytes, repeats)) }
                },
                setVolume: { id, volume in
                    self.lock.withLock { self.volumeCalls.append((id, volume)) }
                },
                stop: { id in
                    self.lock.withLock { self.stopped.append(id) }
                },
                plainWave: { data in
                    self.lock.withLock { self.decodeCount += 1 }
                    return onDecode?(data)
                },
                dispatch: { work in
                    self.lock.withLock { self.queued.append(work) }
                }
            )
        }

        func queuedWork() -> [() -> Void] {
            lock.withLock { queued }
        }

        func drain() {
            while let work = lock.withLock({ queued.isEmpty ? nil : queued.removeFirst() }) {
                work()
            }
        }

        func snapshot() -> (opened: [Float], started: [(UInt32, [UInt8], Int32)], volumeCalls: [(UInt32, Float)], stopped: [UInt32], decodeCount: Int, queuedCount: Int) {
            lock.withLock { (opened, started, volumeCalls, stopped, decodeCount, queued.count) }
        }
    }

    func testPlayThenStopSkipsDecodingAndStarting() {
        let recorder = Recorder()
        let sound = HostSound(Data([1, 2, 3]), calls: recorder.calls())
        XCTAssertTrue(sound.play())
        XCTAssertTrue(sound.stop())
        XCTAssertFalse(sound.stop())
        recorder.drain()
        let state = recorder.snapshot()
        XCTAssertEqual(state.opened, [1])
        XCTAssertEqual(state.stopped, [1])
        XCTAssertEqual(state.decodeCount, 0)
        XCTAssertTrue(state.started.isEmpty)
    }

    func testStopDuringDecodeSkipsStarting() {
        let recorder = Recorder()
        var sound: HostSound?
        sound = HostSound(Data([1, 2, 3]), calls: recorder.calls(onDecode: { _ in
            sound?.stop()
            return [9, 8, 7]
        }))
        XCTAssertTrue(sound?.play() == true)
        recorder.drain()
        let state = recorder.snapshot()
        XCTAssertEqual(state.decodeCount, 1)
        XCTAssertEqual(state.stopped, [1])
        XCTAssertTrue(state.started.isEmpty)
    }

    func testSecondPlaySkipsStaleDecodeAndStartsLatestID() {
        let recorder = Recorder()
        let sound = HostSound(Data([4, 5]), repeats: 2, calls: recorder.calls(onDecode: { _ in [7, 6] }))
        XCTAssertTrue(sound.play())
        XCTAssertTrue(sound.play())
        let queued = recorder.queuedWork()
        XCTAssertEqual(queued.count, 2)
        queued[0]()
        var state = recorder.snapshot()
        XCTAssertEqual(state.stopped, [1])
        XCTAssertEqual(state.decodeCount, 0)
        XCTAssertTrue(state.started.isEmpty)
        queued[1]()
        state = recorder.snapshot()
        XCTAssertEqual(state.decodeCount, 1)
        XCTAssertEqual(state.started.count, 1)
        XCTAssertEqual(state.started[0].0, 2)
        XCTAssertEqual(state.started[0].1, [7, 6])
        XCTAssertEqual(state.started[0].2, 2)
    }

    func testVolumeUpdatesUseLockedIDAndSkipZeroID() {
        let recorder = Recorder()
        let sound = HostSound(Data([1, 2]), calls: recorder.calls())
        sound.volume = 0.25
        XCTAssertEqual(sound.volume, 0.25)
        XCTAssertTrue(recorder.snapshot().volumeCalls.isEmpty)
        XCTAssertTrue(sound.play())
        sound.volume = 0.75
        XCTAssertTrue(sound.stop())
        sound.volume = 0.5
        let state = recorder.snapshot()
        XCTAssertEqual(state.opened, [0.25])
        XCTAssertEqual(state.volumeCalls.count, 1)
        XCTAssertEqual(state.volumeCalls[0].0, 1)
        XCTAssertEqual(state.volumeCalls[0].1, 0.75)
    }

    func testStopDuringOpenStopsOpenedIDAndSkipsDispatch() {
        let recorder = Recorder()
        var sound: HostSound?
        sound = HostSound(Data([1, 2]), calls: recorder.calls(onOpen: { _ in
            sound?.stop()
        }))
        XCTAssertFalse(sound?.play() == true)
        let state = recorder.snapshot()
        XCTAssertEqual(state.opened, [1])
        XCTAssertEqual(state.stopped, [1])
        XCTAssertEqual(state.queuedCount, 0)
    }

    func testVolumeChangedDuringOpenAppliesLatestVolume() {
        let recorder = Recorder()
        var sound: HostSound?
        sound = HostSound(Data([1, 2]), calls: recorder.calls(onOpen: { _ in
            sound?.volume = 0.25
        }))
        XCTAssertTrue(sound?.play() == true)
        let state = recorder.snapshot()
        XCTAssertEqual(state.opened, [1])
        XCTAssertEqual(state.volumeCalls.count, 1)
        XCTAssertEqual(state.volumeCalls[0].0, 1)
        XCTAssertEqual(state.volumeCalls[0].1, 0.25)
    }

    func testConcurrentPlayStopAndVolumeStayConsistent() {
        let recorder = Recorder()
        let sound = HostSound(Data([1, 2, 3]), calls: recorder.calls(onDecode: { _ in [1, 2, 3] }))
        let group = DispatchGroup()
        let queue = DispatchQueue(label: "host-sound-race", attributes: .concurrent)
        for index in 0..<200 {
            group.enter()
            queue.async {
                switch index % 3 {
                case 0:
                    _ = sound.play()
                case 1:
                    _ = sound.stop()
                default:
                    sound.volume = Float(index % 10) / 10
                    _ = sound.volume
                }
                group.leave()
            }
        }
        group.wait()
        _ = sound.stop()
        recorder.drain()
        let state = recorder.snapshot()
        XCTAssertTrue(state.volumeCalls.allSatisfy { $0.0 != 0 })
        XCTAssertTrue(state.stopped.allSatisfy { $0 != 0 })
        XCTAssertEqual(Set(state.stopped).count, state.stopped.count)
        XCTAssertEqual(Set(state.stopped), Set(state.opened.indices.map { UInt32($0 + 1) }))
        XCTAssertTrue(state.started.isEmpty)
    }

    func testConcurrentAsyncDecodeWithPlayStopAndVolumeDoesNotLeakOrDeadlock() {
        let queue = DispatchQueue(label: "host-sound-async", attributes: .concurrent)
        let decodeGroup = DispatchGroup()
        let lock = NSLock()
        var opened: [UInt32] = []
        var stopped: [UInt32] = []
        var volumeCalls: [UInt32] = []
        var nextID: UInt32 = 0
        let calls = HostSound.Calls(
            open: { _ in
                lock.withLock {
                    nextID += 1
                    opened.append(nextID)
                    return nextID
                }
            },
            start: { _, _, _ in },
            setVolume: { id, _ in
                lock.withLock { volumeCalls.append(id) }
            },
            stop: { id in
                lock.withLock { stopped.append(id) }
            },
            plainWave: { data in [UInt8](data) },
            dispatch: { work in
                decodeGroup.enter()
                queue.async {
                    defer { decodeGroup.leave() }
                    work()
                }
            }
        )
        let sound = HostSound(Data([1, 2, 3]), calls: calls)
        let group = DispatchGroup()
        for index in 0..<200 {
            group.enter()
            queue.async {
                switch index % 3 {
                case 0:
                    _ = sound.play()
                case 1:
                    _ = sound.stop()
                default:
                    sound.volume = Float(index % 10) / 10
                    _ = sound.volume
                }
                group.leave()
            }
        }
        group.wait()
        _ = sound.stop()
        decodeGroup.wait()
        lock.withLock {
            XCTAssertTrue(volumeCalls.allSatisfy { $0 != 0 })
            XCTAssertTrue(stopped.allSatisfy { $0 != 0 })
            XCTAssertEqual(Set(stopped).count, stopped.count)
            XCTAssertEqual(Set(stopped), Set(opened))
        }
    }

    func testWaveEncodesNaNAsSilenceInWholeNumberPCM() {
        let samples: [Float] = [.nan, -.nan, .signalingNaN, -.infinity, -1, 0, 1, .infinity]
        let sound = LoomAudioPayload(sampleRate: 8000, channels: 1, frames: samples.count, samples: samples)
        let bytes = HostSounds.wave(sound, wholeNumbers: true)
        let pcm = stride(from: 44, to: bytes.count, by: 2).map { index in
            Int16(bitPattern: UInt16(bytes[index]) | (UInt16(bytes[index + 1]) << 8))
        }
        XCTAssertEqual(pcm, [0, 0, 0, -32767, -32767, 0, 32767, 32767])
    }
}

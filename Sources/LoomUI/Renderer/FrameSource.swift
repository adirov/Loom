#if LOOM_PORTABLE && !os(Android)
import CLoomHost
import Foundation
import LoomUI

extension LoomFrames {
    static func pump() {
        guard let source else { return }
        var key = [UInt8](repeating: 0, count: 4096)
        while true {
            let ask = loom_frames_ask_into(&key, key.count)
            guard ask.kind != 0 else { return }
            let name = String(decoding: key.prefix(Int(ask.key_length)), as: UTF8.self)
            switch ask.kind {
            case 1: open(name)
            case 2: frames(name, ask)
            default: source.close(name)
            }
        }
    }

    private static func open(_ key: String) {
        let answer: @Sendable (LoomFrameInfo?) -> Void = { info in
            DispatchQueue.main.async {
                let bytes = Array(key.utf8)
                guard let info, let width = UInt32(exactly: info.width), let height = UInt32(exactly: info.height),
                      let frames = UInt32(exactly: info.frames), let rate = UInt32(exactly: info.rate)
                else { return loom_frames_source_failed(bytes, bytes.count) }
                loom_frames_source_opened(bytes, bytes.count, width, height, frames, rate, info.tintable)
            }
        }
        source?.open(key, reply: answer)
    }

    private static func frames(_ key: String, _ ask: LoomFrameAsk) {
        let request = ask.request
        let answer: @Sendable (LoomFrameBytes?) -> Void = { frames in
            DispatchQueue.main.async {
                guard let frames, !frames.data.isEmpty, let rowBytes = UInt32(exactly: frames.rowBytes) else { return loom_frames_failed(request) }
                _ = loom_frames_answer(request, rowBytes, frames.data, frames.data.count)
            }
        }
        source?.frames(key, first: Int(ask.first), count: Int(ask.count), step: Int(ask.step), width: Int(ask.width), height: Int(ask.height), reply: answer)
    }
}
#endif

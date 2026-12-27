import Foundation
import LoomCore
import LoomUI

extension LoomView: LoomAudioHost {
    public var audioPlugin: LoomAudioPlugin? { plugin(LoomAudioPlugin.self) }
}

extension LoomAudio {
    private static let memoryPressure: DispatchSourceMemoryPressure = {
        let source = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)
        source.setEventHandler { LoomAudioLibrary.clearCache() }
        source.resume()
        return source
    }()

    static func watchMemoryPressure() { _ = memoryPressure }

    static func registerViews() {
        LoomPlugins.register { view, document in
            LoomAudioPlugin.applies(to: document) ? LoomAudioPlugin(view: view) : nil
        }
    }
}

extension LoomAudioPlugin: LoomPageAudio {
    package var pageAudioAllowed: Bool { allowed }
    package var usesPageScene: Bool { (view as? LoomView)?.presentsPageScenes == true && !needsSpatialElements }

    package func endPageAudio() {
        pageListener = nil
        loading = loading.filter { !$0.value.key.hasPrefix("~r") }
        for voice in session.voices where voice.active && voice.key.hasPrefix("~r") { session.stop(key: voice.key, fade: 0) }
    }

    package func receiveAudio(_ reader: inout LoomRustReader) {
        guard let value = reader.value(), let x = reader.double(), let y = reader.double(), let range = reader.double() else { return }
        if value != configValue { applyConfig(value) }
        if config.range == nil {
            var settings = session.settings
            settings.range = spatial3D == nil ? Float(range) : 0
            if settings != session.settings { session.update(settings: settings) }
        }
        pageListener = SIMD3(Float(x), Float(y), 0)
        session.setGamePaused(config.paused || spatial.contains { $0.spatialPaused })
        updateListener()
        while !reader.isAtEnd {
            guard let code = reader.byte(), let key = reader.text() else { return }
            if code == 0 { guard let fade = reader.double() else { return }; stop(key, fade: fade); continue }
            let name = code == 2 ? reader.text() : nil
            guard let volume = reader.double(), let pitch = reader.double() else { return }
            let pan = name == nil ? 0 : reader.double(), reach = name == nil ? 0 : reader.double()
            let limit = name == nil ? 0 : reader.byte(), pitched = name == nil ? 0 : reader.byte()
            guard let spatial = reader.byte(), let x = reader.double(), let y = reader.double() else { return }
            let point = spatial == 0 ? nil : SIMD3(Float(x), Float(y), 0)
            if let name, let pan, let reach, let limit, let pitched {
                if !key.isEmpty { stop(key, fade: 0) }
                load(name, key: key, volume: Float(volume), pitch: Float(pitch), point: point) { [weak self] clip, wanted in
                    self?.session.play(clip, key: key, volume: wanted.volume, pan: Float(pan), pitch: wanted.pitch, loop: !key.isEmpty,
                                       limit: Int(limit), at: wanted.point, range: Float(reach), pitched: pitched != 0)
                }
            } else {
                for ticket in loading.keys where loading[ticket]?.key == key { loading[ticket]?.point = point }
                for voice in session.voices where voice.active && voice.key == key { voice.position = point; voice.positional = point != nil }
                set(key, volume: Float(volume), pitch: Float(pitch))
            }
        }
        schedule()
    }

    public static func attach(to view: LoomView, engine: LoomAudioEngine) -> LoomAudioPlugin {
        LoomAudioPlugin(view: view, engine: engine)
    }

    public var renderOrder: Int { 1000 }

    public func didRender(_ view: LoomView) {
        if !usesPageScene { pageListener = nil; didRender() }
        else { spatial = view.spatialAudioSources; spatial3D = spatial.first { $0.spatialIs3D } }
    }
    public func detach(_ view: LoomView) { detach() }
}

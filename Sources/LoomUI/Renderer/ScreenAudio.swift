#if LOOM_PORTABLE
import Foundation
import Loom2D
import Loom3D
import LoomAudio
import LoomCore
import LoomUI

extension Screen: LoomAudioHost {
    public var bounds: CGRect { CGRect(origin: .zero, size: size) }
    public var sounds: LoomAudioAssetSource? { hostingView?.sounds ?? ownSounds }
    public var spatialAudioSources: [LoomSpatialAudioSource] { [physicsSimulation as LoomSpatialAudioSource?, scenes?.first].compactMap { $0 } }
    public var audioPlugin: LoomAudioPlugin? { sound }

    func renderPageSounds() {
        sound?.didRender()
        for child in nested.values where child.drawsRustPage { child.renderPageSounds() }
    }
    public var loomIsVisible: Bool {
        guard let parent else { return RenderWindows.all.contains { $0.screen === self } }
        return parent.loomIsVisible && parent.nested.values.contains { $0 === self }
    }
}
#endif

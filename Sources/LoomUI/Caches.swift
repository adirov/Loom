import Foundation
import LoomCore

public enum LoomCaches {
    private static var pressure: DispatchSourceMemoryPressure?

    public static var textBytes: Int { TextRasterizer.shared.cacheBytes }
    public static var imageBytes: Int {
        let bytes = ImageLayer.cache.bytes + ImageLayer.placeholders.bytes + LoomDrawnBox.cache.bytes + FlatImageKey.cache.bytes + BareFlatTextKey.cache.bytes + LoomImagePipeline.cachedBytes
            + RadialRaster.cache.bytes + BarLayer.knobs.bytes
        #if LOOM_NO_SWIFT_ENGINE
        return bytes
        #else
        return bytes + ChartTextCache.labels.bytes
        #endif
    }
    public static var vectorBytes: Int { LoomVectorRender.cache.bytes + LoomIconRaster.shared.statistics.bytes }

    public static func purge() {
        TextRasterizer.shared.purge()
        LoomBitmap.purgePools()
        LoomSharedTextBoxes.shared.removeAll()
        LoomGlyphInk.shared.purge()
        ImageLayer.cache.removeAll()
        ImageLayer.placeholders.removeAll()
        LoomDrawnBox.cache.removeAll()
        FlatImageKey.cache.removeAll()
        BareFlatTextKey.cache.removeAll()
        #if (DEBUG || LOOM_BENCH) && os(macOS)
        BareFlatTextKey.purgeScenes()
        GPUIText.purge()
        #endif
        LoomImagePipeline.purge()
        LoomVectorRender.cache.removeAll()
        LoomIconRaster.shared.removeAll()
        RadialRaster.cache.removeAll()
        BarLayer.knobs.removeAll()
        #if !LOOM_NO_SWIFT_ENGINE
        ChartTextCache.clear()
        #endif
        SpinnerLayer.purgeFrames()
        LoomWallpaperGradient.purgeImages()
        FireTimerPainter.masks.removeAll()
        LoomShaderSurfacePool.shared.removeAll()
        LoomDocumentCache.purge()
        LoomUserPrelude.purgeRetained()
    }

    private static let relief = LoomAllocatorRelief(
        now: { LoomHostClock.now },
        schedule: { DispatchQueue.main.asyncAfter(deadline: .now() + $0, execute: $1) },
        release: { DispatchQueue.global(qos: .utility).async { _ = malloc_zone_pressure_relief(nil, 0) } }
    )

    public static func relieveAllocatorSoon(after delay: Double = 2) {
        relief.request(after: delay)
    }

    static func relievesAllocator(closedLayers: Int) -> Bool {
        #if (DEBUG || LOOM_BENCH) && os(macOS)
        return LoomAllocatorRelief.paysOff(closedLayers: closedLayers, drawsWithGPUI: LoomGPUIHost.enabled)
        #else
        return LoomAllocatorRelief.paysOff(closedLayers: closedLayers, drawsWithGPUI: false)
        #endif
    }

    static func watchMemoryPressure() {
        guard pressure == nil else { return }
        let source = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)
        source.setEventHandler { purge() }
        source.resume()
        pressure = source
    }
}

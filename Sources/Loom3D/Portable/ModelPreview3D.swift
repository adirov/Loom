import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public extension Loom3D {
    static func modelPixels(in page: LoomRustSession, viewport: CGSize, width: Int, height: Int, payload: Data) -> [UInt8]? {
        guard let handle = page.handle, width > 0, height > 0 else { return nil }
        let data = Array(payload)
        return try? handle.use {
            loom_page_model_pixels($0, Float(viewport.width), Float(viewport.height), width, height, data, data.count)
        }.bytes()
    }
}

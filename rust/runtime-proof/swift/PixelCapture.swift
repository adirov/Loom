#if LOOM_PIXEL_PROOF
import CLoomHost
import Foundation
#if os(macOS)
import ImageIO
#endif
import LoomCore
@_spi(PixelProof) import LoomRenderer
import LoomTools
import LoomUI
enum PixelCapture {
    static weak var painting: Screen?
    static var scale = 0.0, time = 0.0
    static let whiteHost = ProcessInfo.processInfo.environment["LOOM_PROOF_WHITE_HOST"] != nil
    static var paintedScale: Float?, unbound = [String]()
    static func word(_ value: Int) -> [UInt8] { [0, 8, 16, 24].map { UInt8(truncatingIfNeeded: value >> $0) } }
    static func installTextQueries() throws {
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        let environment = try LoomRenderer.Environment(typesetter: type)
        for (name, query) in LoomStandardLibrary.environmentQueries where name.hasPrefix("text.") {
            LoomStandardLibrary.environmentQueries[name] = { args, _ in
                if ["text.measure", "text.size", "text.drawingSize"].contains(name),
                   let measured = LoomTextMeasure.hostMeasurement(name, args, layout: type) { return measured }
                return query(args, environment)
            }
        }
    }
    static func install(_ value: String?) throws {
        guard let value, let factor = Double(value), [1, 1.25, 1.5, 2, 2.5].contains(factor) else { throw LoomToolError("expected pixel scale 1, 1.25, 1.5, 2 or 2.5") }
        scale = factor
        GlassHost.capturing = ProcessInfo.processInfo.environment["LOOM_PROOF_ACTIVE"] == "1"
        DesktopStage.install()
        LoomView.makeSurface = { [make = LoomView.makeSurface] request in
            guard let screen = make?(request) as? Screen else { return nil }
            screen.clock.useRecordedTime()
            screen.images.proofCatalogDark = screen.painter.palette.isDark
            if ProcessInfo.processInfo.environment["LOOM_PROOF_SLOT_AUDIT"] == "1" {
                screen.images.unboundMedia = { if painting != nil { unbound.append($0) } }
            }
            screen.images.supplementalMedia = { name, size in
                let frame = loom_host_fixture_animation(name, max(size.width, size.height) * factor, PixelCapture.time)
                return frame.id == 0 ? nil : HostPicture(id: frame.id)
            }
            return screen
        }
    }
    static func hover(_ runtime: LoomRustSession, _ x: Double, _ y: Double) {
        guard let surface = runtime.delegate as? Screen, surface.runtime === runtime else { return }
        surface.move(CGPoint(x: x, y: y), held: false)
    }
    static func write(_ step: Int, runtime: LoomRustSession, size: CGSize, time: Double, to output: FileHandle = .standardOutput) throws {
        guard let surface = runtime.delegate as? Screen, surface.runtime === runtime, runtime.root != nil else { throw LoomToolError("missing desktop surface") }
        painting = surface
        defer { painting = nil }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        defer { try? FileManager.default.removeItem(at: file) }
        (self.time, paintedScale) = (time, nil)
        guard loom_host_capture(file.path, Float(size.width), Float(size.height), Float(scale), { w,h,s,_ in
            guard s == Float(PixelCapture.scale), let screen = PixelCapture.painting else { return }
            if PixelCapture.whiteHost { loom_quad(0, 0, w, h, 0, 0, 0, 0, 0xffffffff, 0, 0) }
            PixelCapture.unbound.removeAll(keepingCapacity: true)
            screen.frame(CGSize(width: Double(w), height: Double(h)), scale: Double(s), time: PixelCapture.time)
            PixelCapture.paintedScale = s
        }, { _,_,_,_,_,_ in }, { _,_,_,_,_ in }, { _,_,_ in }, { _ in false }),
              paintedScale == Float(scale) else { throw LoomToolError("missing RGBA8 capture") }
        #if os(macOS)
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
              image.bitsPerComponent == 8, image.bitsPerPixel == 32, image.alphaInfo == .last,
              image.bitmapInfo.intersection(.byteOrderMask) != .byteOrder32Little,
              let bytes = image.dataProvider?.data as Data?, bytes.count >= image.height * image.bytesPerRow
        else { throw LoomToolError("missing RGBA8 capture") }
        #else
        let image = loom_proof_png(file.path)
        defer { loom_proof_png_free(image) }
        guard image.width > 0 else { throw LoomToolError("missing RGBA8 capture") }
        let bytes = Data(bytes: image.pixels.data, count: image.pixels.length)
        #endif
        let (width, height) = (size.width * CGFloat(scale), size.height * CGFloat(scale))
        guard (floor(width)...ceil(width)).contains(CGFloat(image.width)), (floor(height)...ceil(height)).contains(CGFloat(image.height)) else { throw LoomToolError("snapshot dimensions differ from the requested viewport") }
        for name in unbound { output.write(Data("SLT1".utf8) + Data(word(name.utf8.count)) + Data(name.utf8)) }
        output.write(Data((whiteHost ? "LPXW" : "LPX1").utf8) + Data([step, Int(scale == scale.rounded() ? scale : scale * 100), image.width, image.height].flatMap(word)))
        if image.bytesPerRow == image.width * 4 { return output.write(bytes.prefix(image.height * image.bytesPerRow)) }
        for start in stride(from: 0, to: image.height * image.bytesPerRow, by: image.bytesPerRow) {
            output.write(bytes[start..<start + image.width * 4])
        }
    }
}
#endif

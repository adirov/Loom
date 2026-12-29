import AppKit
import LoomCore
import LoomCoreAnimationCA

final class LoomFramesLayer: LoomHostedPlaybackLayer {
    static let reels = LoomReels<CGImage>(make: LoomFramesLayer.images)
    static var reducesMotion: () -> Bool = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    static var lateness = 0.0

    let layer: CALayer = {
        let layer = CALayer()
        layer.contentsGravity = .resizeAspect
        layer.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull()]
        return layer
    }()
    var onPlaybackEvent: ((Value) -> Void)?
    var playsMedia: Bool { true }

    private let number = LoomFramesLayer.reels.element()
    private var name = "", color: CGColor?
    private var pixels = (width: 0, height: 0)
    private var isPlayable = false
    private var installed = ""
    private var timer: Timer?

    deinit {
        timer?.invalidate()
        let number = number
        if Thread.isMainThread {
            LoomFramesLayer.reels.forget(number)
        } else {
            DispatchQueue.main.async { LoomFramesLayer.reels.forget(number) }
        }
    }

    func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        if name != element.style.image, !element.style.image.split(separator: ":").contains("keep") {
            stop()
            layer.contents = nil
        }
        name = element.style.image
        color = name.split(separator: ":").contains("tint") ? theme.color(element.style.foreground, default: "accent") : nil
        func side(_ points: CGFloat) -> Int {
            let rounded = (points * scale).rounded()
            guard rounded.isFinite else { return Int(UInt32.max) }
            return Int(UInt32(exactly: max(1, rounded)) ?? UInt32.max)
        }
        pixels = (side(size.width), side(size.height))
        layer.frame = CGRect(origin: .zero, size: size)
        refresh()
    }

    func tell(_ runtime: @escaping () -> LoomRustSession?, as instance: UInt32) {
        onPlaybackEvent = { event in runtime()?.pageSession?.send([.int(3), .int(Int(instance)), .int(36), .list([event])]) }
    }

    func setPlayable(_ playable: Bool) {
        guard playable != isPlayable else { return }
        isPlayable = playable
        refresh()
    }

    private func refresh() {
        let reels = LoomFramesLayer.reels
        let shown = reels.show(number, name: name, width: pixels.width, height: pixels.height, isShown: isPlayable, isReduced: LoomFramesLayer.reducesMotion())
        timer?.invalidate()
        timer = nil
        var pictures = shown.pictures
        if let color, shown.isTintable, !pictures.isEmpty {
            let key = (color.components ?? []).map { String(Double($0).bitPattern) }.joined(separator: ",")
            pictures = reels.coloured(shown, key) { LoomFramesLayer.colour($0, color) } ?? []
        }
        if pictures.isEmpty {
            reels.wait(self) { [weak self] in self?.refresh() }
            if shown.isHeldBack { wake(in: 0.25) }
        } else {
            show(pictures, shown)
        }
        for event in shown.events {
            DispatchQueue.main.async { [weak self, name] in
                if self?.name == name { self?.onPlaybackEvent?(event) }
            }
        }
        reels.pump()
    }

    private func show(_ pictures: [CGImage], _ shown: LoomReels<CGImage>.Shown) {
        let key = "\(name) \(shown.numbers.first ?? 0) \(pictures.count) \(color?.components ?? [])"
        let end = shown.passes > 0 ? shown.seconds * Double(shown.passes) - shown.elapsed : .infinity
        guard shown.seconds > 0, shown.piece > 0 || pictures.count > 1 else {
            if shown.seconds > 0, end.isFinite { wake(in: end) }
            stop()
            layer.contents = pictures.first
            return
        }
        let now = layer.convertTime(CACurrentMediaTime(), from: nil), start = now - shown.elapsed
        if shown.piece == 0 {
            if end.isFinite { wake(in: end) }
            guard installed != key || layer.animation(forKey: "loom.frames") == nil else { return }
            stop()
            installed = key
            let animation = keyframes(pictures, times: (0...pictures.count).map(shown.time(of:)), begin: start)
            animation.repeatCount = shown.passes == 0 ? .infinity : Float(shown.passes)
            if shown.passes > 0 {
                layer.contents = name.split(separator: ":").contains("end=first") ? pictures.first : pictures.last
            } else {
                layer.contents = pictures.first
            }
            layer.add(animation, forKey: "loom.frames")
            return
        }
        let identity = "\(name) \(pixels) \(shown.piece) \(color?.components ?? [])"
        if installed != identity {
            layer.removeAllAnimations()
            installed = identity
            layer.contents = pictures.first
        }
        for part in 0..<2 {
            let from = part * shown.piece
            guard from < pictures.count else { break }
            let piece = Array(pictures[from..<min(from + shown.piece, pictures.count)])
            let number = shown.number + part
            let name = "loom.frames.\(number)"
            guard layer.animation(forKey: name) == nil else { continue }
            let first = number * shown.piece
            let times = (first...first + piece.count).map { shown.time(of: $0) - shown.time(of: first) }
            let animation = keyframes(piece, times: times, begin: start + shown.time(of: first))
            animation.fillMode = .forwards
            animation.isRemovedOnCompletion = false
            layer.add(animation, forKey: name)
        }
        for key in layer.animationKeys() ?? [] where key.hasPrefix("loom.frames.") {
            if let number = Int(key.dropFirst("loom.frames.".count)), number < shown.number - 1 {
                layer.removeAnimation(forKey: key)
            }
        }
        wake(in: min(shown.time(of: (shown.number + 1) * shown.piece) - shown.elapsed, end))
    }

    private func wake(in seconds: Double) {
        let next = Timer(timeInterval: max(0.01, seconds + 0.005) + LoomFramesLayer.lateness, repeats: false) { [weak self] _ in self?.refresh() }
        RunLoop.main.add(next, forMode: .common)
        timer = next
    }

    private func stop() {
        installed = ""
        layer.removeAllAnimations()
    }

    private func keyframes(_ pictures: [CGImage], times: [Double], begin: Double) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: "contents")
        animation.values = pictures
        animation.keyTimes = times.map { NSNumber(value: $0 / times[pictures.count]) }
        animation.calculationMode = .discrete
        animation.duration = times[pictures.count]
        animation.beginTime = begin
        return animation
    }

    private static func images(_ frames: LoomFrameBytes, width: Int, height: Int, count: Int) -> [CGImage]? {
        let size = frames.rowBytes.multipliedReportingOverflow(by: height)
        guard frames.rowBytes >= width * 4, !size.overflow, count > 0, frames.data.count / count == size.partialValue,
              let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        let layout = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        let pictures = (0..<count).compactMap { number -> CGImage? in
            let start = number * size.partialValue, row = width * 4
            var data = Data()
            if frames.rowBytes == row {
                data = Data(frames.data[start..<start + size.partialValue])
            } else {
                data.reserveCapacity(row * height)
                for line in 0..<height { data.append(contentsOf: frames.data[start + line * frames.rowBytes..<start + line * frames.rowBytes + row]) }
            }
            guard let provider = CGDataProvider(data: data as CFData) else { return nil }
            return CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: row, space: space,
                           bitmapInfo: layout, provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        }
        return pictures.count == count ? pictures : nil
    }

    private static func colour(_ picture: CGImage, _ color: CGColor) -> CGImage? {
        let bounds = CGRect(x: 0, y: 0, width: picture.width, height: picture.height)
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: picture.width, height: picture.height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
        context.draw(picture, in: bounds)
        context.setBlendMode(.sourceIn)
        context.setFillColor(color)
        context.fill(bounds)
        return context.makeImage()
    }
}

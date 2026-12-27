import AppKit
import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class ChatBubbleSliceMaskTests: XCTestCase {
    private final class ScaleWindow: NSWindow {
        var scale: CGFloat = 1
        override var backingScaleFactor: CGFloat { scale }
    }

    private let size = CGSize(width: 143, height: 57)
    private let authoredSize = CGSize(width: 38, height: 32)
    private let slice = "slice 16 21 15 16"
    private let center = CGRect(x: (21 + 0.49) / 38, y: (16 + 0.49) / 32, width: 0.02 / 38, height: 0.02 / 32)

    private func bitmap(size: CGSize, scale: CGFloat) throws -> CGContext {
        let width = Int(size.width * scale), height = Int(size.height * scale)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                              bytesPerRow: width * 4, space: space,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue))
        context.scaleBy(x: scale, y: scale)
        context.clear(CGRect(origin: .zero, size: size))
        return context
    }

    private func maskImage(scale: CGFloat) throws -> CGImage {
        let context = try bitmap(size: authoredSize, scale: scale)
        context.setFillColor(CGColor(gray: 0, alpha: 1))
        context.addPath(CGPath(roundedRect: CGRect(x: 6, y: 1, width: 31, height: 30),
                               cornerWidth: 9, cornerHeight: 9, transform: nil))
        context.fillPath()
        context.move(to: CGPoint(x: 1, y: 1))
        context.addQuadCurve(to: CGPoint(x: 7, y: 8), control: CGPoint(x: 6, y: 3))
        context.addLine(to: CGPoint(x: 12, y: 1))
        context.closePath()
        context.fillPath()
        return try XCTUnwrap(context.makeImage())
    }

    private func maskSpec(caps: Value, scale: Value, flip: Value = .bool(true), name: String = "bubble.mask") -> Value {
        .record(["image": .string(name), "slice": caps, "assetScale": scale, "flipOwner": flip])
    }

    private func fixture(assetScale: CGFloat, windowScale: CGFloat, sourceImage: CGImage? = nil,
                         initialMask: Value? = nil, retirementTransition: String? = nil,
                         attachToWindow: Bool = true, authoredBackdrop: String? = nil) throws -> (ScaleWindow, LoomView, CGImage, CGImage) {
        _ = NSApplication.shared
        let bubble = authoredBackdrop ?? """
        ZStack(alignment: .topLeading) {
            Image("bubble.fill").contentMode("stretch").frame(width: width, height: 57)
        }.frame(width: width, height: 57).mask(spec).preventsCapture(capture)
          .animation(duration: 1, curve: "linear", delay: delay)
          .keyframes(width: sizeKeyframes ? [143, 183, 143] : [], height: sizeKeyframes ? [57, 77, 57] : [],
                     times: [0, 0.5, 1], duration: 1, curve: "linear", delay: delay).id("bubble")
        """
        let content: String
        if let retirementTransition {
            content = """
            ZStack(alignment: .topLeading) {
                \(bubble)
                Rect().frame(width: 13, height: 13).fill(.accent).mask("capsule").offset(x: 213).id("ordinary")
            }.frame(width: 243, height: 57).animation(duration: 0.2, curve: "linear")
              .transition("\(retirementTransition)").id("family")
            """
        } else {
            content = bubble
        }
        let document = try LoomCompiler.compile("""
        state spec = null
        state present = true
        state capture = false
        state width = 143
        state delay = 0
        state sizeKeyframes = false
        ZStack(alignment: .topLeading) {
            if present {
                \(content)
            }
        }
        """)
        let mask = try sourceImage ?? maskImage(scale: assetScale)
        let fillBitmap = try bitmap(size: CGSize(width: 32, height: 32), scale: 1)
        fillBitmap.setFillColor(CGColor(red: 0.1, green: 0.65, blue: 0.3, alpha: 1))
        fillBitmap.fill(CGRect(x: 0, y: 0, width: 32, height: 32))
        let fill = try XCTUnwrap(fillBitmap.makeImage())
        var theme = LoomTheme.light
        theme.images = { name in name == "bubble.mask" ? mask : name == "bubble.fill" ? fill : nil }
        let view = LoomView(document: document, theme: theme, initialState: [
            "spec": initialMask ?? maskSpec(caps: .string(slice), scale: .double(assetScale))
        ], frame: CGRect(x: 0, y: 0, width: size.width + 100, height: size.height), trust: .app, rendersInitially: false)
        let window = ScaleWindow(frame: view.frame)
        window.scale = windowScale
        window.colorSpace = .sRGB
        let host = FlippedContainer(frame: view.frame)
        host.wantsLayer = true
        window.contentView = host
        if attachToWindow {
            view.adoptBacking(of: window)
            host.addSubview(view)
        }
        view.updateNow()
        if attachToWindow { LoomLayerTransaction.flush() }
        return (window, view, mask, fill)
    }

    private func pixels(_ layer: CALayer, scale: CGFloat) throws -> Data {
        let context = try bitmap(size: size, scale: scale)
        layer.render(in: context)
        return Data(bytes: try XCTUnwrap(context.data), count: context.bytesPerRow * context.height)
    }

    func testSourceImageReusingASlicedLayerUsesTheWholeBitmap() throws {
        let images = FakeImageSource()
        var theme = LoomTheme.light
        let bubble = try maskImage(scale: 2)
        let name = "sliced." + UUID().uuidString
        theme.images = { $0 == name ? bubble : nil }
        let view = try rendered("""
        state name = "\(name)"
        state mode = "\(slice)"
        VStack { Image(name).contentMode(mode).frame(width: 90, height: 45).id("image") }
        """, width: 160, height: 60, theme: theme, images: images)
        let layer = try XCTUnwrap(view.element(id: "image")?.renderObject as? ImageLayer)
        XCTAssertEqual(layer.contentsCenter, center)
        let unit = CGRect(x: 0, y: 0, width: 1, height: 1)
        for synchronous in [true, false] {
            images.synchronous = synchronous
            view.runtime.set("name", .string("peer:1"))
            view.runtime.set("mode", .string("stretch"))
            view.updateNow()
            XCTAssertTrue(view.element(id: "image")?.renderObject === layer)
            if !synchronous {
                XCTAssertNil(layer.contents)
                try XCTUnwrap(images.loads.last).update(FakeImageSource.image("peer:1"), false)
            }
            XCTAssertTrue(layer.contents as AnyObject? === FakeImageSource.image("peer:1"))
            XCTAssertEqual(layer.contentsCenter, unit)
            view.runtime.set("name", .string(name))
            view.runtime.set("mode", .string(slice))
            view.updateNow()
            XCTAssertEqual(layer.contentsCenter, center)
        }
        layer.reset()
        XCTAssertEqual(layer.contentsCenter, unit)
    }

    func testUnmaskedSnapshotRenderPreservesTheLiveSliceMask() throws {
        let (_, view, _, _) = try fixture(assetScale: 1, windowScale: 1, attachToWindow: false)
        let element = try XCTUnwrap(view.element(id: "bubble"))
        let layer = try XCTUnwrap(element.renderObject as? LoomLayer)
        let mask = try XCTUnwrap(layer.mask as? LoomSlicedImageMask)
        let context = try bitmap(size: size, scale: 1)
        let previousOwnerFlip = mask.previousOwnerFlip
        XCTAssertNotNil(previousOwnerFlip)

        LoomLayerTransaction.begin(animated: false)
        LoomView.renderLayerWithoutMask(layer, in: context)
        LoomLayerTransaction.commit()

        XCTAssertTrue(layer.mask === mask)
        XCTAssertTrue(layer.isGeometryFlipped)
        XCTAssertEqual(mask.previousOwnerFlip, previousOwnerFlip)
        XCTAssertTrue(layer.modelHasMask)
    }

    private func reference(in window: ScaleWindow, fill: CGImage, mask: CGImage, assetScale: CGFloat) throws -> CALayer {
        let bounds = CGRect(origin: .zero, size: size)
        let backdrop = NSView(frame: bounds)
        backdrop.wantsLayer = true
        try XCTUnwrap(window.contentView).addSubview(backdrop)
        let owner = try XCTUnwrap(backdrop.layer)
        owner.isGeometryFlipped = true
        owner.masksToBounds = true
        let gradientHost = CALayer()
        gradientHost.anchorPoint = .zero
        gradientHost.frame = bounds
        owner.addSublayer(gradientHost)
        let fillLayer = CALayer()
        fillLayer.anchorPoint = .zero
        fillLayer.frame = bounds
        fillLayer.contentsScale = window.scale
        fillLayer.contentsGravity = .resize
        fillLayer.contents = fill
        gradientHost.addSublayer(fillLayer)
        let maskLayer = CALayer()
        maskLayer.anchorPoint = .zero
        maskLayer.frame = owner.bounds
        maskLayer.contentsScale = assetScale
        maskLayer.contentsGravity = .resize
        maskLayer.contentsCenter = center
        maskLayer.contents = mask
        owner.mask = maskLayer
        LoomLayerTransaction.flush()
        return owner
    }

    private func assertDirectMask(assetScale: CGFloat, windowScale: CGFloat) throws {
        let (window, view, mask, fill) = try fixture(assetScale: assetScale, windowScale: windowScale)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        XCTAssertEqual(element.style.mask, maskSpec(caps: .string(slice), scale: .double(assetScale)))
        let owner = try XCTUnwrap(element.renderObject as? CALayer)
        let direct = try XCTUnwrap(owner.mask)
        XCTAssertEqual(owner.bounds, CGRect(origin: .zero, size: size))
        XCTAssertEqual(owner.contentsScale, windowScale)
        XCTAssertTrue(owner.isGeometryFlipped)
        XCTAssertEqual(direct.frame, owner.bounds)
        XCTAssertEqual(direct.bounds, owner.bounds)
        XCTAssertEqual(direct.anchorPoint, .zero)
        XCTAssertEqual(direct.contentsScale, assetScale)
        XCTAssertEqual(direct.contentsGravity, .resize)
        XCTAssertEqual(direct.contentsCenter, center)
        XCTAssertTrue((direct.contents as AnyObject?) === mask)
        XCTAssertTrue(direct.sublayers?.isEmpty ?? true)

        let legacy = try reference(in: window, fill: fill, mask: mask, assetScale: assetScale)
        let legacyMask = try XCTUnwrap(legacy.mask)
        let root = try XCTUnwrap(window.contentView?.layer)
        XCTAssertFalse(legacyMask.contentsAreFlipped())
        XCTAssertFalse(direct.contentsAreFlipped())
        XCTAssertEqual(signedCorners(owner, direct, root), signedCorners(legacy, legacyMask, root))
        let expected = try pixels(legacy, scale: windowScale)
        let actual = try pixels(owner, scale: windowScale)
        XCTAssertEqual(actual, expected)

        func alpha(_ data: Data, _ x: CGFloat, _ y: CGFloat) -> UInt8 {
            let i = Int(y * windowScale) * Int(size.width * windowScale) + Int(x * windowScale)
            return data[i * 4 + 3]
        }
        XCTAssertEqual(alpha(actual, 1, 1), 0)
        XCTAssertLessThan(alpha(actual, 1, size.height - 2), alpha(actual, 4, size.height - 3))
        XCTAssertEqual(alpha(expected, 4, 2), 0)
        XCTAssertGreaterThan(alpha(expected, 4, size.height - 3), 127)
        XCTAssertEqual(alpha(actual, 4, 2), 0)
        XCTAssertGreaterThan(alpha(actual, 4, size.height - 3), 127)
        XCTAssertEqual(alpha(actual, 3, size.height / 2), 0)
        XCTAssertEqual(alpha(actual, 9, size.height / 2), 255)
        for x in [CGFloat(22), size.width / 2, size.width - 17] {
            XCTAssertEqual(alpha(actual, x, size.height / 2), 255)
        }

        legacyMask.contentsScale = windowScale
        if assetScale != windowScale { XCTAssertNotEqual(try pixels(legacy, scale: windowScale), expected) }
        legacy.mask = nil
        let negative = try pixels(legacy, scale: windowScale)
        XCTAssertNotEqual(negative, expected)
        XCTAssertEqual(alpha(negative, 1, 1), 255)
        XCTAssertEqual(alpha(negative, size.width / 2, size.height / 2), 255)

        view.runtime.set("spec", .record(["image": .string("bubble.mask"), "slice": .string(slice), "assetScale": .double(assetScale)]))
        view.updateNow()
        LoomLayerTransaction.flush()
        XCTAssertFalse(owner.isGeometryFlipped)
        XCTAssertTrue(owner.mask === direct)
        XCTAssertTrue(direct.contentsAreFlipped())
        XCTAssertNotEqual(try pixels(owner, scale: windowScale), expected)
    }

    private func signedCorners(_ owner: CALayer, _ mask: CALayer, _ root: CALayer) -> [CGPoint] {
        [CGPoint(x: mask.frame.minX, y: mask.frame.minY), CGPoint(x: mask.frame.maxX, y: mask.frame.maxY)]
            .map { owner.convert($0, to: root) }
    }

    func testDirectMaskMatchesSingleLayerReferenceAtOneAndTwoTimesScale() throws {
        try assertDirectMask(assetScale: 1, windowScale: 1)
        try assertDirectMask(assetScale: 2, windowScale: 2)
    }

    func testSingleImageBackdropMatchesWrappedBackdropAtFractionalGeometry() throws {
        for scale in [CGFloat(1), 2] {
            for (width, height, x, y) in [(120.375, 47.375, 9.375, 6.125), (120.1875, 46.1875, 9.125, 6.125)] {
                let fill = """
                Image("bubble.fill").contentMode("stretch").frame(width: \(width), height: \(height))
                """
                let effects = """
                .mask(spec).offset(x: \(x), y: \(y)).id("bubble")
                """
                let wrapped = """
                ZStack(alignment: .topLeading) {
                    \(fill)
                }.frame(width: \(width), height: \(height))\(effects)
                """
                let (oldWindow, oldView, mask, _) = try fixture(assetScale: scale, windowScale: scale, authoredBackdrop: wrapped)
                defer { oldWindow.close() }
                let (newWindow, newView, _, _) = try fixture(assetScale: scale, windowScale: scale, sourceImage: mask,
                                                                  authoredBackdrop: fill + effects)
                defer { newWindow.close() }
                oldView.backgroundToken = "clear"
                newView.backgroundToken = "clear"
                let old = try XCTUnwrap(oldView.element(id: "bubble")?.renderObject as? LoomLayer)
                let new = try XCTUnwrap(newView.element(id: "bubble")?.renderObject as? ImageLayer)
                XCTAssertFalse(old.edgeAntialiasingMask.isEmpty)
                XCTAssertTrue(new.edgeAntialiasingMask.isEmpty)
                XCTAssertNotNil(new.contents)
                XCTAssertEqual(old.convert(old.bounds, to: oldView.content), new.convert(new.bounds, to: newView.content))
                let oldMask = try XCTUnwrap(old.mask)
                let newMask = try XCTUnwrap(new.mask)
                XCTAssertTrue(new.isGeometryFlipped)
                XCTAssertFalse(newMask.contentsAreFlipped())
                XCTAssertTrue((newMask.contents as AnyObject?) === mask)
                XCTAssertEqual(newMask.contentsScale, scale)
                XCTAssertEqual(newMask.contentsCenter, oldMask.contentsCenter)
                XCTAssertEqual(newMask.frame, oldMask.frame)

                let expected = try pixels(oldView.content, scale: scale)
                XCTAssertTrue(expected.enumerated().contains { $0.offset % 4 == 3 && $0.element == 255 })
                XCTAssertTrue(expected.enumerated().contains { $0.offset % 4 == 3 && $0.element == 0 })
                XCTAssertEqual(try pixels(newView.content, scale: scale), expected,
                               "Backdrop ink at \(scale)×, frame (\(x), \(y), \(width), \(height))")
            }
        }
    }

    func testAuthoredCapsKeepTheirPointSizesInAWindowWithADifferentScale() throws {
        try assertDirectMask(assetScale: 2, windowScale: 1)
    }

    func testAbsentAndInvalidSliceOptionsReuseTheRegularImageMaskPath() throws {
        let (window, view, mask, _) = try fixture(assetScale: 2, windowScale: 1)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        let owner = try XCTUnwrap(element.renderObject as? CALayer)
        let direct = try XCTUnwrap(owner.mask)
        let invalid: [(Value, Value)] = [
            (.null, .double(2)), (.string(slice), .null),
            (.string("sliced 16 21 15 16"), .double(2)), (.string("slice16 21 15 16"), .double(2)),
            (.string("slice 16"), .double(2)), (.string("slice 16 21 15 16 1"), .double(2)),
            (.string("slice 16 21 15 16 garbage"), .double(2)), (.string("slice 16 -21 15 16"), .double(2)),
            (.string("slice 16 21 15 nan"), .double(2)), (.string("slice 16 21 16 16"), .double(2)),
            (.string("slice 16 22 15 16"), .double(2)),
            (.string(slice), .double(0)), (.string(slice), .double(-1)), (.string(slice), .double(.infinity)),
            (.string(slice), .double(.leastNonzeroMagnitude)), (.string(slice), .bool(true)), (.string(slice), .string("2"))
        ]
        var regular: CALayer?
        for (caps, scale) in invalid {
            view.runtime.set("spec", maskSpec(caps: caps, scale: scale))
            view.updateNow()
            let current = try XCTUnwrap(owner.mask)
            if let regular { XCTAssertTrue(current === regular) }
            regular = current
            XCTAssertFalse(current === direct)
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertTrue((current.contents as AnyObject?) === mask)
            XCTAssertEqual(current.frame, owner.bounds)
            XCTAssertEqual(current.anchorPoint, CGPoint(x: 0.5, y: 0.5))
            XCTAssertEqual(current.contentsScale, 1)
            XCTAssertEqual(current.contentsGravity, .resizeAspect)
            XCTAssertEqual(current.contentsCenter, CGRect(x: 0, y: 0, width: 1, height: 1))
        }

        view.runtime.set("spec", maskSpec(caps: .string(slice), scale: .int(2)))
        view.updateNow()
        let restored = try XCTUnwrap(owner.mask)
        XCTAssertFalse(restored === regular)
        XCTAssertEqual(restored.anchorPoint, .zero)
        XCTAssertEqual(restored.contentsCenter, center)
        XCTAssertTrue(owner.isGeometryFlipped)

        view.runtime.set("spec", maskSpec(caps: .string(slice), scale: .int(2), name: "missing"))
        view.updateNow()
        XCTAssertNil(owner.mask)
        XCTAssertFalse(owner.isGeometryFlipped)
    }

    func testUncappedAxisStretchesAcrossThinSources() throws {
        for (dimensions, caps, expected) in [
            (CGSize(width: 0.5, height: 5), "slice 2 0 2 0", CGRect(x: 0, y: 2.49 / 5, width: 1, height: 0.02 / 5)),
            (CGSize(width: 5, height: 0.5), "slice 0 2 0 2", CGRect(x: 2.49 / 5, y: 0, width: 0.02 / 5, height: 1)),
            (CGSize(width: 0.5, height: 0.5), "slice 0 0 0 0", CGRect(x: 0, y: 0, width: 1, height: 1))
        ] {
            let context = try bitmap(size: dimensions, scale: 2)
            context.setFillColor(CGColor(gray: 0, alpha: 1))
            context.fill(CGRect(origin: .zero, size: dimensions))
            let image = try XCTUnwrap(context.makeImage())
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 1, sourceImage: image)
            defer { window.close() }
            view.runtime.set("spec", maskSpec(caps: .string(caps), scale: .int(2)))
            view.updateNow()
            let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? CALayer)
            let mask = try XCTUnwrap(owner.mask)
            XCTAssertTrue(owner.isGeometryFlipped)
            XCTAssertEqual(mask.contentsCenter, expected)
            XCTAssertEqual(mask.contentsScale, 2)
            XCTAssertEqual(mask.contentsGravity, .resize)
            XCTAssertTrue((mask.contents as AnyObject?) === image)
        }
    }

    func testOptOutReplacementAndReuseRestoreTheOriginalOwnerOrientation() throws {
        let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        let owner = try XCTUnwrap(element.renderObject as? LoomLayer)
        let direct = maskSpec(caps: .string(slice), scale: .int(2))
        let originalMask = try XCTUnwrap(owner.mask)
        XCTAssertTrue(owner.isGeometryFlipped)
        for flip in [Value.null, .bool(false), .int(1), .string("true")] {
            view.runtime.set("spec", maskSpec(caps: .string(slice), scale: .int(2), flip: flip))
            view.updateNow()
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertTrue(owner.mask === originalMask)
            XCTAssertEqual(owner.mask?.contentsCenter, center)
        }
        for replacement in [Value.string("circle"), .string("capsule"), .string("row"), .string("thumb"), .null] {
            view.runtime.set("spec", direct)
            view.updateNow()
            let current = try XCTUnwrap(owner.mask)
            XCTAssertTrue(owner.isGeometryFlipped)
            view.runtime.set("spec", replacement)
            view.updateNow()
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertFalse(owner.mask === current)
        }
        view.runtime.set("spec", direct)
        view.updateNow()
        let nested = view.renderer.maskHost(owner)
        XCTAssertTrue(owner.mask === nested)
        XCTAssertFalse(owner.isGeometryFlipped)

        for previous in [true, false] {
            owner.isGeometryFlipped = previous
            view.renderer.applyEffects(owner, element, element.style)
            let mask = try XCTUnwrap(owner.mask as? LoomSlicedImageMask)
            XCTAssertTrue(owner.isGeometryFlipped)
            view.renderer.detach(element)
            XCTAssertEqual(owner.isGeometryFlipped, previous)
            XCTAssertNil(owner.mask)
            XCTAssertNil(mask.previousOwnerFlip)
            XCTAssertTrue(mask.animationKeys()?.isEmpty ?? true)
            view.runtime.set("spec", .string("circle"))
            view.updateNow()
            XCTAssertTrue(element.renderObject as? LoomLayer === owner)
            XCTAssertTrue(owner.mask is LoomPathLayer)
            XCTAssertEqual(owner.isGeometryFlipped, previous)
            view.runtime.set("spec", direct)
            view.updateNow()
            owner.mask = nil
        }
    }

    func testRecycledOwnerHandsItsDirectMaskToTheNextOwner() throws {
        let (window, view, mask, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        let owner = try XCTUnwrap(element.renderObject as? LoomLayer)
        let direct = try XCTUnwrap(owner.slicedImageMask)
        let before = try pixels(owner, scale: 2)

        view.renderer.detach(element)
        XCTAssertNil(owner.mask)
        XCTAssertNil(direct.superlayer)
        XCTAssertFalse(owner.isGeometryFlipped)
        XCTAssertNil(direct.previousOwnerFlip)
        XCTAssertEqual(view.renderer.slicedMasks.filter { $0 === direct }.count, 1)
        view.renderer.spareSlicedMask(direct)
        XCTAssertEqual(view.renderer.slicedMasks.filter { $0 === direct }.count, 1)

        view.runtime.set("spec", maskSpec(caps: .string(slice), scale: .int(2)))
        view.updateNow()
        let reattached = try XCTUnwrap(element.renderObject as? LoomLayer)
        XCTAssertTrue(reattached.slicedImageMask === direct)
        XCTAssertFalse(view.renderer.slicedMasks.contains { $0 === direct })
        XCTAssertTrue(reattached.isGeometryFlipped)
        XCTAssertEqual(direct.contentsCenter, center)
        XCTAssertTrue((direct.contents as AnyObject?) === mask)
        XCTAssertEqual(direct.frame, reattached.bounds)
        XCTAssertEqual(try pixels(reattached, scale: 2), before)
    }

    func testColdCaptureUsesPlaceholderAndCancelsOnRetirementOrRecycle() throws {
        try XCTSkipUnless(LoomCaptureMask.isAvailable)
        for duration in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, retirementTransition: "", attachToWindow: false)
            defer { window.close() }
            let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
            let direct = try XCTUnwrap(owner.slicedImageMask)
            XCTAssertNil(owner.presentation())
            XCTAssertTrue(owner.isGeometryFlipped)

            view.runtime.set("capture", .bool(true))
            view.updateNow()
            let pending = try XCTUnwrap(LoomCaptureMask.request(on: owner))
            let placeholder = try XCTUnwrap(owner.mask as? LoomCaptureMask.Placeholder)
            XCTAssertNil(placeholder.contents)
            XCTAssertEqual(placeholder.frame, owner.bounds)
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertNil(direct.previousOwnerFlip)
            XCTAssertTrue(direct.animationKeys()?.isEmpty ?? true)

            view.structuralAnimation = duration
            view.runtime.set("present", .bool(false))
            view.updateNow()
            XCTAssertNil(LoomCaptureMask.request(on: owner))
            if duration > 0 {
                XCTAssertTrue(owner.mask === placeholder)
            } else {
                XCTAssertNil(owner.mask)
            }
            withExtendedLifetime(pending) {
                LoomCaptureMask.drainForTesting()
                awaitMain()
                XCTAssertFalse(owner.mask is LoomCaptureMask)
                XCTAssertNil(LoomCaptureMask.request(on: owner))
            }
        }
    }

    func testMountedPendingCaptureKeepsDirectMaskUntilNativeOwnerGeometryTakesOver() throws {
        let (window, view, image, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        let owner = try XCTUnwrap(element.renderObject as? LoomLayer)
        let direct = try XCTUnwrap(owner.slicedImageMask)
        let nativeOwnerFlip = try XCTUnwrap(direct.previousOwnerFlip)
        mount(window, view)
        XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)

        let pending = LoomCaptureMask.Request(element: element)
        LoomCaptureMask.setRequest(pending, on: owner)
        view.runtime.set("capture", .bool(true))
        view.runtime.set("width", .int(203))
        view.updateNow()
        XCTAssertTrue(owner.mask === direct)
        XCTAssertTrue(owner.isGeometryFlipped)
        XCTAssertTrue(pending.element?.style.preventsCapture == true)
        XCTAssertTrue(owner.animatedImageMask === direct)
        XCTAssertNotNil(direct.animation(forKey: "bounds"))
        XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)
        view.content.timeOffset += 0.35
        XCTAssertEqual(try presentedWidth(owner, in: window), 164, accuracy: 0.05)

        let capture = LoomCaptureMask()
        LoomCaptureMask.setRequest(nil, on: owner)
        view.renderer.captureMasks.append(capture)
        view.renderer.applyEffects(owner, element, element.style)
        XCTAssertTrue(owner.mask === capture)
        XCTAssertEqual(owner.isGeometryFlipped, nativeOwnerFlip)
        XCTAssertNil(direct.previousOwnerFlip)
        XCTAssertTrue(direct.animationKeys()?.isEmpty ?? true)
        let nested = try XCTUnwrap(capture.mask as? LoomSlicedImageMask)
        XCTAssertFalse(nested === direct)
        XCTAssertTrue((nested.contents as AnyObject?) === image)
        XCTAssertEqual(nested.frame, capture.bounds)
        XCTAssertEqual(nested.contentsCenter, center)
        XCTAssertEqual(nested.contentsScale, 2)
        XCTAssertNil(nested.previousOwnerFlip)
        flushPresentation(in: window)
        let installed = try XCTUnwrap(owner.presentation())
        XCTAssertEqual(installed.isGeometryFlipped, nativeOwnerFlip)
        XCTAssertTrue(installed.mask?.model() === capture)

        view.runtime.set("capture", .bool(false))
        view.updateNow()
        XCTAssertTrue(owner.isGeometryFlipped)
        XCTAssertTrue(owner.mask is LoomSlicedImageMask)
        XCTAssertNil(capture.mask)
    }

    private func mount(_ window: ScaleWindow, _ view: LoomView) {
        window.orderFront(nil)
        view.content.speed = 0
        view.content.timeOffset = 1000
        flushPresentation(in: window)
    }

    private func flushPresentation(in window: ScaleWindow) {
        window.displayIfNeeded()
        LoomLayerTransaction.flush()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
    }

    private func presentedBubble(_ owner: CALayer, in window: ScaleWindow) throws -> CALayer {
        flushPresentation(in: window)
        let modelMask = try XCTUnwrap(owner.mask)
        let root = try XCTUnwrap(window.contentView?.layer?.presentation())
        let displayedOwner = try XCTUnwrap(owner.presentation())
        let displayedMask = try XCTUnwrap(displayedOwner.mask)
        XCTAssertFalse(displayedOwner === owner)
        XCTAssertFalse(displayedMask === modelMask)
        XCTAssertTrue(displayedMask.model() === modelMask)
        XCTAssertTrue(displayedOwner.isGeometryFlipped)
        XCTAssertFalse(displayedMask.contentsAreFlipped())
        XCTAssertEqual(displayedMask.bounds.width, displayedOwner.bounds.width, accuracy: 0.01)
        XCTAssertEqual(displayedMask.bounds.height, displayedOwner.bounds.height, accuracy: 0.01)
        let maskCorners = signedCorners(displayedOwner, displayedMask, root)
        let ownerCorners = [displayedOwner.bounds.origin, CGPoint(x: displayedOwner.bounds.maxX, y: displayedOwner.bounds.maxY)]
            .map { displayedOwner.convert($0, to: root) }
        for (mask, owner) in zip(maskCorners, ownerCorners) {
            XCTAssertEqual(mask.x, owner.x, accuracy: 0.01)
            XCTAssertEqual(mask.y, owner.y, accuracy: 0.01)
        }
        return displayedOwner
    }

    private func presentedWidth(_ owner: CALayer, in window: ScaleWindow) throws -> CGFloat {
        try presentedBubble(owner, in: window).bounds.width
    }

    func testMountedStructuralRemovalClearsOnlyTheRetiredDirectMask() throws {
        for (transition, duration) in [("grow|shrink", 0.0), ("fade", 0.0), ("", 0.2), ("", 0.0)] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, retirementTransition: transition)
            defer { window.close() }
            let family = try XCTUnwrap(view.element(id: "family")?.renderObject as? LoomLayer)
            let host = try XCTUnwrap(family.superlayer)
            let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
            let mask = try XCTUnwrap(owner.slicedImageMask)
            let ordinary = try XCTUnwrap(view.element(id: "ordinary")?.renderObject as? LoomLayer)
            let ordinaryMask = try XCTUnwrap(ordinary.mask)
            XCTAssertTrue(owner.superlayer === family)
            mount(window, view)
            XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)

            view.runtime.set("width", .int(203))
            view.updateNow()
            XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)
            view.content.timeOffset += 0.24
            let beforeExit = try presentedWidth(owner, in: window)
            XCTAssertGreaterThan(beforeExit, 143)
            XCTAssertNotNil(mask.animation(forKey: "bounds"))

            view.structuralAnimation = duration
            view.runtime.set("present", .bool(false))
            view.updateNow()
            let animated = !transition.isEmpty || duration > 0
            if animated {
                XCTAssertTrue(family.superlayer === host)
                XCTAssertTrue(owner.mask === mask)
                XCTAssertNotNil(family.animation(forKey: "retire"))
                XCTAssertEqual(try presentedWidth(owner, in: window), beforeExit, accuracy: 0.01)
                view.content.timeOffset += 0.07
                XCTAssertGreaterThan(try presentedWidth(owner, in: window), beforeExit)
                let displayedFamily = try XCTUnwrap(family.presentation())
                XCTAssertGreaterThan(displayedFamily.opacity, 0)
                XCTAssertLessThan(displayedFamily.opacity, 1)

                view.runtime.set("present", .bool(true))
                view.updateNow()
                let incomingOwner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
                let incomingMask = try XCTUnwrap(incomingOwner.slicedImageMask)
                XCTAssertFalse(incomingOwner === owner)
                XCTAssertFalse(incomingMask === mask)

                let content = view.content
                let mediaTime = CACurrentMediaTime()
                let parentTime = try XCTUnwrap(content.superlayer).convertTime(mediaTime, from: nil)
                LoomLayerTransaction.begin(animated: false)
                content.beginTime = parentTime - content.timeOffset
                content.timeOffset = 0
                content.speed = 1
                LoomLayerTransaction.commit()
                let deadline = Date(timeIntervalSinceNow: 2)
                while family.superlayer != nil && Date() < deadline {
                    flushPresentation(in: window)
                }
                XCTAssertTrue(incomingOwner.isGeometryFlipped)
                XCTAssertTrue(incomingOwner.mask === incomingMask)
                XCTAssertTrue(ordinary.mask === ordinaryMask)
            }

            XCTAssertNil(family.superlayer)
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertNil(owner.mask)
            XCTAssertNil(mask.previousOwnerFlip)
            XCTAssertTrue(mask.animationKeys()?.isEmpty ?? true)
        }
    }

    func testMountedReplacementJoinsAnActiveOrdinaryOrDelayedResize() throws {
        for delay in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, initialMask: .string("circle"))
            defer { window.close() }
            let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
            XCTAssertTrue(owner.mask is LoomPathLayer)
            mount(window, view)

            view.runtime.set("delay", .double(delay))
            view.runtime.set("width", .int(203))
            view.updateNow()
            flushPresentation(in: window)
            view.content.timeOffset += delay + 0.35
            flushPresentation(in: window)
            let expanding = try XCTUnwrap(owner.presentation()).bounds.width
            XCTAssertGreaterThan(expanding, 143)
            XCTAssertLessThan(expanding, 203)

            let spec = maskSpec(caps: .string(slice), scale: .int(2))
            view.runtime.set("spec", spec)
            view.updateNow()
            let direct = try XCTUnwrap(owner.slicedImageMask)
            XCTAssertEqual(direct.animation(forKey: "bounds") is CAAnimationGroup, delay > 0)
            XCTAssertEqual(try presentedWidth(owner, in: window), expanding, accuracy: 0.01)

            view.runtime.set("spec", .string("capsule"))
            view.updateNow()
            view.content.timeOffset += 0.25
            flushPresentation(in: window)
            let later = try XCTUnwrap(owner.presentation()).bounds.width
            XCTAssertGreaterThan(later, expanding)
            XCTAssertLessThan(later, 203)
            XCTAssertNil(direct.previousOwnerFlip)

            view.runtime.set("spec", spec)
            view.updateNow()
            XCTAssertFalse(owner.mask === direct)
            XCTAssertEqual(try presentedWidth(owner, in: window), later, accuracy: 0.01)
            view.content.timeOffset += 0.25
            XCTAssertGreaterThan(try presentedWidth(owner, in: window), later)
            view.content.timeOffset += 1
            XCTAssertEqual(try presentedWidth(owner, in: window), 203, accuracy: 0.01)
        }
    }

    func testMountedMaskFollowsWidthAndHeightKeyframePhases() throws {
        let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
        let mask = try XCTUnwrap(owner.slicedImageMask)
        mount(window, view)
        view.runtime.set("delay", .double(0.2))
        view.runtime.set("sizeKeyframes", .bool(true))
        view.updateNow()

        for track in ["width", "height"] {
            let key = "loom.kf." + track
            let ownerGroup = try XCTUnwrap(owner.animation(forKey: key) as? CAAnimationGroup)
            let maskGroup = try XCTUnwrap(mask.animation(forKey: key) as? CAAnimationGroup)
            let ownerTrack = try XCTUnwrap(ownerGroup.animations?.first as? CAKeyframeAnimation)
            let maskTrack = try XCTUnwrap(maskGroup.animations?.first as? CAKeyframeAnimation)
            XCTAssertEqual(maskGroup.duration, ownerGroup.duration)
            XCTAssertEqual(maskTrack.keyPath, "bounds.size." + track)
            XCTAssertEqual(maskTrack.beginTime, ownerTrack.beginTime)
            XCTAssertEqual(maskTrack.keyTimes, ownerTrack.keyTimes)
            XCTAssertEqual(maskTrack.values as? [NSNumber], ownerTrack.values as? [NSNumber])
            XCTAssertNil(mask.animation(forKey: key + ".edge"))
        }

        let phases: [(CFTimeInterval, CGSize)] = [
            (0, size), (0.1, size), (0.35, CGSize(width: 163, height: 67)),
            (0.25, CGSize(width: 183, height: 77)), (0.25, CGSize(width: 163, height: 67)), (0.3, size)
        ]
        for (elapsed, expected) in phases {
            view.content.timeOffset += elapsed
            let current = try presentedBubble(owner, in: window).bounds.size
            XCTAssertEqual(current.width, expected.width, accuracy: 0.05)
            XCTAssertEqual(current.height, expected.height, accuracy: 0.05)
        }
    }

    func testMountedMaskTracksRegularAndDelayedOwnerResizeAcrossRetarget() throws {
        for delay in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
            defer { window.close() }
            let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
            let mask = try XCTUnwrap(owner.mask)
            window.orderFront(nil)
            view.content.speed = 0
            view.content.timeOffset = 1000
            XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)

            view.runtime.set("delay", .double(delay))
            view.runtime.set("width", .int(203))
            view.updateNow()
            XCTAssertEqual(owner.bounds.width, 203)
            XCTAssertEqual(mask.bounds.width, 203)
            XCTAssertEqual(owner.animation(forKey: "bounds") is CAAnimationGroup, delay > 0)
            XCTAssertEqual(mask.animation(forKey: "bounds") is CAAnimationGroup, delay > 0)
            XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)
            view.content.timeOffset += delay + 0.35
            let expanding = try presentedWidth(owner, in: window)
            XCTAssertGreaterThan(expanding, 143)
            XCTAssertLessThan(expanding, 203)

            view.runtime.set("width", .int(113))
            view.updateNow()
            XCTAssertTrue(owner.mask === mask)
            XCTAssertEqual(mask.bounds.width, 113)
            XCTAssertEqual(try presentedWidth(owner, in: window), expanding, accuracy: 0.01)
            view.content.timeOffset += delay + 0.45
            let shrinking = try presentedWidth(owner, in: window)
            XCTAssertLessThan(shrinking, expanding)
            XCTAssertGreaterThan(shrinking, 113)

            view.runtime.set("width", .int(193))
            view.updateNow()
            XCTAssertEqual(try presentedWidth(owner, in: window), shrinking, accuracy: 0.01)
            view.content.timeOffset += delay + 0.45
            let reopening = try presentedWidth(owner, in: window)
            XCTAssertGreaterThan(reopening, shrinking)
            XCTAssertLessThan(reopening, 193)
            view.content.timeOffset += 2
            XCTAssertEqual(try presentedWidth(owner, in: window), 193, accuracy: 0.01)
        }
    }

    func testMountedMaskFollowsRendererAdditiveBoundsAndCancellation() throws {
        let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        let owner = try XCTUnwrap(view.element(id: "bubble")?.renderObject as? LoomLayer)
        let mask = try XCTUnwrap(owner.mask)
        window.orderFront(nil)
        view.content.speed = 0
        view.content.timeOffset = 1000
        _ = try presentedWidth(owner, in: window)
        let curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
        view.renderer.addResidual(owner, from: owner.position, to: owner.position,
                                  oldSize: CGSize(width: 103, height: 57), newSize: owner.bounds.size, curve: curve)
        let key = try XCTUnwrap(owner.animationKeys()?.first { $0.hasPrefix(Renderer.residualPrefix) })
        XCTAssertEqual((mask.animation(forKey: key) as? CABasicAnimation)?.isAdditive, true)
        XCTAssertEqual(try presentedWidth(owner, in: window), 103, accuracy: 0.01)
        view.content.timeOffset += 0.25
        let original = try presentedWidth(owner, in: window)
        XCTAssertGreaterThan(original, 103)
        XCTAssertLessThan(original, 143)

        view.renderer.addResidual(owner, from: owner.position, to: owner.position,
                                  oldSize: CGSize(width: 173, height: 57), newSize: owner.bounds.size, curve: curve)
        view.content.timeOffset += 0.25
        XCTAssertNotEqual(try presentedWidth(owner, in: window), owner.bounds.width)
        owner.removeAnimation(forKey: key)
        XCTAssertNil(mask.animation(forKey: key))
        owner.removeAllAnimations()
        XCTAssertTrue(mask.animationKeys()?.isEmpty ?? true)
        XCTAssertEqual(try presentedWidth(owner, in: window), 143, accuracy: 0.01)
    }
}

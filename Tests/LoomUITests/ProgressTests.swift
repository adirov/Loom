import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ProgressTests: XCTestCase {
    func view(_ source: String) throws -> LoomView {
        return try rendered(source, width: 100, height: 100, encoded: true)
    }

    func testSliderPlaybackIgnoresASeekOutsideTheIntegerRange() throws {
        let v = try view("""
        state seek = 1.0
        ZStack { Slider(0.5, lineWidth: 4).linear([:]).playback(["duration": 10, "seek": seek]).frame(width: 80, height: 20) }
        """)
        for seek in [1e300, -1e300, Double.infinity, Double.nan] {
            v.runtime.set("seek", .double(seek))
            v.updateNow()
            XCTAssertNil(LoomLinearOptions.playback(.record(["duration": .int(10), "seek": .double(seek)]))?.seek)
        }
        XCTAssertEqual(LoomLinearOptions.playback(.record(["duration": .int(10), "seek": .double(2.9)]))?.seek, 2)
    }

    func testRadialProgressSchedulesTransitionsOnCoreAnimation() throws {
        let v = try view("""
        state s = "remote"
        state p = 0
        ZStack { RadialProgress(s, progress: p).frame(width: 40, height: 40).background("#00000099").id("r") }
        """)
        let e = try XCTUnwrap(v.element(id: "r"))
        let l = try XCTUnwrap(e.renderObject as? RadialProgressLayer)
        XCTAssertEqual(l.model.state.glyph, .remote)
        XCTAssertNil(l.arc.animation(forKey: "rotation"))
        XCTAssertNotNil(l.body.contents)
        v.runtime.set("s", .string("fetching"))
        v.runtime.set("p", .double(0.3))
        v.updateNow()
        XCTAssertEqual(l.model.state.glyph, .fetching)
        let flow = try XCTUnwrap(l.model.flowTrack)
        XCTAssertEqual(l.horizon, flow.end + 0.3, accuracy: 0.0001)
        XCTAssertEqual(v.frameClock?.subscriberCount, 1)
        let start = l.body.part
        XCTAssertNotNil(l.body.contents)
        l.draw(at: flow.start + flow.duration / 2)
        XCTAssertNotEqual(l.body.part, start)
        XCTAssertTrue(l.body.drawn)
        l.draw(at: flow.start + flow.duration / 2 + 1.0 / 120)
        XCTAssertTrue(l.body.needsDisplay())
        l.tick(at: flow.start + flow.duration / 2 + 1.0 / 60)
        XCTAssertFalse(l.body.needsDisplay())
        XCTAssertFalse(l.arc.needsDisplay())
        XCTAssertTrue((l.animationKeys() ?? []).isEmpty)
        XCTAssertTrue((l.body.animationKeys() ?? []).isEmpty)
        let rotation = try XCTUnwrap(l.arc.animation(forKey: "rotation") as? CABasicAnimation)
        XCTAssertEqual(rotation.duration, 2, accuracy: 0.001)
        XCTAssertEqual(rotation.beginTime, flow.end, accuracy: 0.0001)
        XCTAssertEqual(rotation.repeatCount, .infinity)
        v.runtime.set("s", .string("success"))
        v.updateNow()
        XCTAssertNotNil(l.model.swapTrack)
        XCTAssertEqual(v.frameClock?.subscriberCount, 1)
        XCTAssertNil(l.arc.animation(forKey: "rotation"))
        l.tick(at: l.horizon)
        XCTAssertEqual(v.frameClock?.subscriberCount, 0)
        XCTAssertEqual(l.model.ring.alpha, 0)
    }

    func testRadialProgressRemovesItsFinishedRotationAtTheLastTick() throws {
        let v = try view("""
        state s = "fetching"
        state p = 0.5
        ZStack { RadialProgress(s, progress: p).frame(width: 40, height: 40).background("#00000099").id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        XCTAssertEqual((l.arc.animation(forKey: "rotation") as? CABasicAnimation)?.repeatCount, .infinity)
        v.runtime.set("s", .string("play"))
        v.updateNow()
        let fading = try XCTUnwrap(l.arc.animation(forKey: "rotation") as? CABasicAnimation)
        XCTAssertTrue(fading.repeatDuration.isFinite)
        l.tick(at: l.horizon)
        XCTAssertNil(l.arc.animation(forKey: "rotation"))
        XCTAssertNil(l.spin.shown)
        XCTAssertEqual(v.frameClock?.subscriberCount ?? 0, 0)
        v.runtime.set("s", .string("fetching"))
        v.updateNow()
        XCTAssertNotNil(l.arc.animation(forKey: "rotation"))
    }

    func testRadialProgressRingFadesThroughOpacityWithoutRedrawing() throws {
        let v = try view("""
        state s = "fetching"
        state p = 0.5
        ZStack { RadialProgress(s, progress: p).frame(width: 40, height: 40).background("#00000099").id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        v.runtime.set("s", .string("play"))
        v.updateNow()
        let ring = try XCTUnwrap(l.model.ring.alphaTrack)
        let progress = try XCTUnwrap(l.model.ring.progressTrack)
        let fadeStart = max(ring.start + ring.delay, progress.start + progress.delay + progress.duration)
        let fadeEnd = ring.start + ring.delay + ring.duration
        l.draw(at: fadeStart + (fadeEnd - fadeStart) * 0.25)
        let part = l.arc.part
        XCTAssertEqual(part, .ring(RadialRingKey(alpha: 1, progress: 1)))
        let early = l.arc.opacity
        XCTAssertGreaterThan(early, 0)
        XCTAssertLessThan(early, 1)
        l.arc.displayIfNeeded()
        l.draw(at: fadeStart + (fadeEnd - fadeStart) * 0.75)
        XCTAssertEqual(l.arc.part, part)
        XCTAssertFalse(l.arc.needsDisplay())
        XCTAssertLessThan(l.arc.opacity, early)
        l.tick(at: l.horizon)
        XCTAssertEqual(l.arc.opacity, 1)
        XCTAssertNil(l.arc.contents)
    }

    func testAMovingRadialRingNeedsNoCommitOfItsOwn() throws {
        let v = try view("""
        state p = 0.1
        ZStack { RadialProgress("fetching", progress: p).frame(width: 40, height: 40).background("#00000099").id("r") }
        """)
        let window = RetinaTestWindow(v, deferred: true)
        defer { window.close() }
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        l.tick(at: l.horizon)
        var shown: Set<RadialRaster.Part> = []
        XCTAssertEqual(FrameCommitTests.commitsBetweenFrames(of: v, frames: 140) { frame in
            if frame < 30 { v.runtime.set("p", .double(0.1 + Double(frame) / 40)) }
            if let part = l.arc.part { shown.insert(part) }
        }, 0)
        XCTAssertGreaterThan(shown.count, 10)
    }

    func testAMovingRadialRingShowsAnUprightPictureThatIsNotKept() throws {
        let v = try view("""
        state p = 0.0
        ZStack { RadialProgress("fetching", progress: p).frame(width: 40, height: 40).color("#ffffff").id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        v.runtime.set("p", .double(1))
        v.updateNow()
        let track = try XCTUnwrap(l.model.ring.progressTrack)
        for step in 1 ... 3 {
            l.draw(at: track.start + track.delay + track.duration * Double(step) / 10)
            l.arc.displayIfNeeded()
        }
        let paint = try XCTUnwrap(l.paint), part = try XCTUnwrap(l.arc.part)
        guard case let .ring(ring) = part else { return XCTFail("no ring") }
        XCTAssertTrue((0.05 ... 0.45).contains(ring.progress), "\(ring.progress)")
        XCTAssertFalse(RadialRaster.cache.keys.contains(.init(paint: paint, part: part)))
        let contents = try XCTUnwrap(l.arc.contents as AnyObject?)
        XCTAssertEqual(CFGetTypeID(contents), CGImage.typeID)
        let picture = contents as! CGImage, side = 80
        let canvas = try XCTUnwrap(LoomRasterSpace.context(width: side, height: side))
        canvas.draw(picture, in: CGRect(x: 0, y: 0, width: side, height: side))
        let bytes = [UInt8](try XCTUnwrap(canvas.makeImage()?.dataProvider?.data) as Data)
        let radius = RadialProgressGlyphGeometry.ringPathDiameter(diameter: 40, lineWidth: paint.lineWidth, twist: paint.twist) / 2
        func alpha(at turn: CGFloat, upsideDown: Bool) -> UInt8 {
            let angle = 2 * .pi * turn - .pi / 2, y = 20 + radius * sin(angle)
            return bytes[Int((upsideDown ? 40 - y : y) * 2) * canvas.bytesPerRow + Int((20 + radius * cos(angle)) * 2) * 4 + 3]
        }
        XCTAssertGreaterThan(alpha(at: ring.progress / 2, upsideDown: false), 200)
        XCTAssertEqual(alpha(at: ring.progress / 2, upsideDown: true), 0)
    }

    func testRadialPicturesOfOneSizeShareASurfaceAndKeepTheirPixels() throws {
        let paint = RadialPaint(diameter: 48, scale: 2, foreground: LoomTheme.rgb(0xffffff), lineWidth: 2, twist: true, clockwise: true, cutout: false, iconOffset: .zero)
        var surfaces: [CGContext] = [], pictures: [CGImage] = []
        for step in 1 ... 3 {
            pictures.append(try XCTUnwrap(RadialRaster.make(paint) {
                surfaces.append($0)
                RadialRaster.ring($0, paint, alpha: 1, progress: CGFloat(step) / 4)
            }))
        }
        XCTAssertTrue(surfaces.allSatisfy { $0 === surfaces[0] })
        XCTAssertEqual(Set(try pictures.map { try XCTUnwrap($0.dataProvider?.data) as Data }).count, 3)
    }

    func testRadialProgressFirstStateIsNotAnimatedAndRestingImagesAreShared() throws {
        let v = try view("""
        ZStack { RadialProgress("play").frame(width: 40, height: 40).background("#00000099").id("r"); RadialProgress("play").frame(width: 40, height: 40).background("#00000099").id("q") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        let q = try XCTUnwrap(v.element(id: "q")?.renderObject as? RadialProgressLayer)
        XCTAssertNotNil(l.body.contents)
        XCTAssertTrue((l.body.contents as AnyObject) === (q.body.contents as AnyObject))
        XCTAssertNil(l.arc.contents)
        for layer in [l, l.body, l.arc, l.cut] { XCTAssertTrue((layer.animationKeys() ?? []).isEmpty) }
        XCTAssertEqual(v.frameClock?.subscriberCount ?? 0, 0)
    }

    func testRadialProgressAnimatedFalseAndForce() throws {
        let v = try view("""
        state s = "remote"
        state p = 0
        state a = false
        state f = false
        ZStack { RadialProgress(s, progress: p, animated: a, force: f, twist: false).frame(width: 40, height: 40).id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        v.runtime.set("s", .string("fetching"))
        v.runtime.set("p", .double(0.4))
        v.updateNow()
        XCTAssertNil(l.model.flowTrack)
        XCTAssertNil(l.model.swapTrack)
        XCTAssertNil(l.model.ring.alphaTrack)
        XCTAssertEqual(l.model.ring.alpha, 1)
        XCTAssertNotNil(l.model.ring.progressTrack)
        XCTAssertEqual(l.horizon, l.model.ring.progressTrack!.end, accuracy: 0.0001)
        XCTAssertEqual(l.model.ring.displayedProgress, 0, accuracy: 0.0001)
        guard case let .body(key, _, _)? = l.body.part else { return XCTFail("no body picture") }
        XCTAssertEqual(key.content, .glyph(.fetching))
        XCTAssertEqual(l.arc.part, .ring(RadialRingKey(alpha: 1, progress: 0)))
        v.runtime.set("a", .bool(true))
        v.runtime.set("f", .bool(true))
        v.runtime.set("p", .double(0.7))
        v.updateNow()
        XCTAssertNil(l.model.ring.progressTrack)
        XCTAssertEqual(l.model.ring.displayedProgress, 0.7, accuracy: 0.0001)
    }

    func testReducedMotionKeepsAGlyphChangeStillAcrossARelayout() throws {
        hold(RadialProgressLayer.reduceMotion, { true }) { RadialProgressLayer.reduceMotion = $0 }
        let v = try view("""
        state s = "play"
        state tint = "#ffffff"
        ZStack { RadialProgress(s).frame(width: 40, height: 40).color(tint).id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        v.runtime.set("s", .string("success"))
        v.updateNow()
        v.runtime.set("tint", .string("#ff0000"))
        v.updateNow()
        let swap = try XCTUnwrap(l.model.swapTrack)
        l.draw(at: swap.start + swap.duration / 2)
        guard case let .body(key, _, _)? = l.body.part else { return XCTFail("no body picture") }
        XCTAssertNotNil(key.old)
        XCTAssertEqual(key.scale, 1)
        XCTAssertEqual(key.oldScale, 1)
    }

    func testRadialProgressCanFinishRingFadeWhenProgressChanges() throws {
        let v = try view("""
        HStack {
            RadialProgress("remote", progress: 0.2).frame(width: 40, height: 40).id("default")
            RadialProgress("remote", progress: ["value": 0.2, "finishFadeOnUpdate": true]).frame(width: 40, height: 40).id("immediate")
        }
        """)
        let normal = try XCTUnwrap(v.element(id: "default")?.renderObject as? RadialProgressLayer)
        let immediate = try XCTUnwrap(v.element(id: "immediate")?.renderObject as? RadialProgressLayer)
        XCTAssertFalse(normal.model.finishRingFadeOnUpdate)
        XCTAssertTrue(immediate.model.finishRingFadeOnUpdate)
        for layer in [normal, immediate] {
            XCTAssertEqual(layer.model.state.progress, 0.2)
            layer.model.set(RadialState(glyph: .impossible, progress: 0.2, force: false), animated: true, at: 100, reduceMotion: false)
            XCTAssertNotNil(layer.model.ring.alphaTrack)
            layer.model.set(RadialState(glyph: .impossible, progress: 0.4, force: false), animated: true, at: 100.07, reduceMotion: false)
        }

        XCTAssertEqual(normal.model.ring.alpha, 0.683039068, accuracy: 0.000001)
        XCTAssertNotNil(normal.model.ring.alphaTrack)
        XCTAssertEqual(immediate.model.ring.alpha, 1)
        XCTAssertNil(immediate.model.ring.alphaTrack)
        XCTAssertEqual(immediate.model.ring.targetProgress, normal.model.ring.targetProgress)
        XCTAssertEqual(immediate.model.ring.displayedProgress, normal.model.ring.displayedProgress)
    }

    func testRadialProgressCanReplayAnIdenticalStatus() throws {
        let v = try view("""
        state glyph = "remote"
        state updateID = 0
        HStack {
            RadialProgress(glyph, progress: ["value": 0.4, "finishFadeOnUpdate": true]).frame(width: 40, height: 40).id("deduplicated")
            RadialProgress(glyph, progress: ["value": 0.4, "finishFadeOnUpdate": true, "updateID": updateID]).frame(width: 40, height: 40).id("replayed")
        }
        """)
        let deduplicated = try XCTUnwrap(v.element(id: "deduplicated")?.renderObject as? RadialProgressLayer)
        let replayed = try XCTUnwrap(v.element(id: "replayed")?.renderObject as? RadialProgressLayer)
        v.runtime.set("glyph", .string("impossible"))
        v.updateNow()
        XCTAssertNotNil(deduplicated.model.ring.alphaTrack)
        XCTAssertNotNil(replayed.model.ring.alphaTrack)
        v.runtime.set("updateID", .int(1))
        v.updateNow()
        XCTAssertNotNil(deduplicated.model.ring.alphaTrack)
        XCTAssertNil(replayed.model.ring.alphaTrack)
        XCTAssertEqual(replayed.model.ring.alpha, 1)
    }

    func testRadialProgressKeepsTurningAfterItsViewRejoinsTheWindow() throws {
        let v = try view("""
        ZStack { RadialProgress("fetching", progress: 0.3).frame(width: 40, height: 40).id("r") }
        """)
        let window = makeWindow(v)
        v.updateNow()
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        let applied = try XCTUnwrap(l.arc.animation(forKey: "rotation") as? CABasicAnimation)
        window.contentView = nil
        l.arc.removeAnimation(forKey: "rotation")
        window.contentView = v
        let revived = try XCTUnwrap(l.arc.animation(forKey: "rotation") as? CABasicAnimation)
        XCTAssertEqual(revived.beginTime, applied.beginTime)
        window.contentView = nil
        window.close()
    }

    func testRadialProgressCutoutMasksTheDisc() throws {
        let v = try view("""
        state s = "fetching"
        ZStack { RadialProgress(s, progress: 0.4, cutout: true, badge: [24, 19, 22, 22]).frame(width: 40, height: 40).background("#ffffff").color("#2481cc").id("r") }
        """)
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        XCTAssertTrue(l.body.mask === l.cut)
        XCTAssertNotNil(l.cut.contents)
        XCTAssertNil(l.arc.contents)
        XCTAssertNotNil(l.cut.animation(forKey: "rotation"))
        XCTAssertEqual(l.paint?.badge, CGRect(x: 24, y: 19, width: 22, height: 22))
        let ring = l.cut.part
        v.runtime.set("s", .string("play"))
        v.updateNow()
        XCTAssertTrue(l.body.mask === l.cut)
        l.draw(at: l.horizon)
        XCTAssertNotEqual(l.cut.part, ring)
        XCTAssertNil(l.body.mask)
    }

    func testInfiniteProgressIndefiniteAndDeterminate() throws {
        let v = try view("""
        state p = nil
        ZStack { InfiniteProgress(p, lineWidth: 2).frame(width: 30, height: 30).id("i") }
        """)
        let l = try XCTUnwrap(v.element(id: "i")?.renderObject as? InfiniteProgressLayer)
        XCTAssertNotNil(l.shape.animation(forKey: "progressIndefinite"))
        XCTAssertNotNil(l.shape.animation(forKey: "progressRotation"))
        v.runtime.set("p", .double(0.5))
        v.updateNow()
        XCTAssertNil(l.shape.animation(forKey: "progressIndefinite"))
        let a = try XCTUnwrap(l.shape.animation(forKey: "progressDeterminate") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.2 + 0.45, accuracy: 0.001)
        XCTAssertEqual(l.shape.strokeEnd, 0.5)
    }

    func testAReusedInfiniteProgressFillsFromEmpty() throws {
        let v = try view("""
        state p = 0.9
        ZStack { InfiniteProgress(p, lineWidth: 2).frame(width: 30, height: 30).id("i") }
        """)
        let l = try XCTUnwrap(v.element(id: "i")?.renderObject as? InfiniteProgressLayer)
        XCTAssertEqual(l.shape.strokeEnd, 0.9)
        l.reset()
        v.runtime.set("p", .double(0.2))
        v.updateNow()
        let a = try XCTUnwrap(l.shape.animation(forKey: "progressDeterminate") as? CABasicAnimation)
        XCTAssertEqual(a.fromValue as? Double, 0)
        XCTAssertEqual(a.toValue as? Double, 0.2)
    }

    func testLinearPlaybackResumesWhenTheViewReturnsToAWindow() throws {
        let v = try view("""
        ZStack { Slider(0.1, min: 0, max: 1, lineWidth: 4).linear(["round": true]).playback(["duration": 1000, "offset": 100]).frame(width: 200, height: 20).id("s") }
        """)
        let bar = try XCTUnwrap((v.element(id: "s")?.renderObject as? BarLayer)?.linear)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        XCTAssertNotNil(progress.animation(forKey: LoomLinearBar.widthKey))
        progress.removeAllAnimations()
        let window = makeWindow(v)
        let a = try XCTUnwrap(progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation)
        XCTAssertEqual(a.timeOffset, 100)
        XCTAssertGreaterThan(a.beginTime, 0)
        window.contentView = nil
        window.close()
    }

    func testLinearPlaybackWithoutABeginKeepsItsStartWhenTheWidthChanges() throws {
        let bar = LoomLinearBar()
        var time: CFTimeInterval = 1000
        bar.now = { time }
        bar.motion(playback: .record(["duration": .double(30)]), fraction: 0, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: nil)
        time += 10
        bar.layout(bounds: CGRect(x: 0, y: 0, width: 300, height: 20), scale: 1)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        let a = try XCTUnwrap(progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation)
        XCTAssertEqual(a.beginTime, 1000)
    }

    func testLinearPlaybackWithoutABeginDoesNotRunAgainAfterItsEnd() throws {
        let bar = LoomLinearBar()
        var time: CFTimeInterval = 1000
        bar.now = { time }
        let bounds = CGRect(x: 0, y: 0, width: 200, height: 20)
        for (elapsed, fraction) in [(0, 0), (31, 0.9), (32, 1)] as [(CFTimeInterval, CGFloat)] {
            time = 1000 + elapsed
            bar.motion(playback: .record(["duration": .double(30)]), fraction: fraction, lineWidth: 4, bounds: bounds, scale: 1, curve: nil)
        }
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        XCTAssertNil(progress.animation(forKey: LoomLinearBar.widthKey))
        XCTAssertFalse(bar.isPlaying)
    }

    func testALinearBarGlidesWithACurveAndStopsWithoutOne() throws {
        let bar = LoomLinearBar(), curve = LoomCurve(kind: .timing("linear"), duration: 0.3, delay: 0)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        func move(_ fraction: CGFloat, _ curve: LoomCurve?, playback: Value = .null) -> CABasicAnimation? {
            bar.motion(playback: playback, fraction: fraction, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: curve)
            return progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation
        }
        XCTAssertNil(move(0.2, curve))
        let glide = try XCTUnwrap(move(0.8, curve))
        XCTAssertEqual(glide.keyPath, "bounds.size.width")
        XCTAssertEqual(glide.fromValue as? Double, 40)
        XCTAssertEqual(glide.toValue as? Double, 160)
        XCTAssertEqual(glide.duration, 0.3)
        XCTAssertNil(move(0.5, nil))
        XCTAssertEqual(progress.bounds.width, 100)
        XCTAssertNil(move(0.5, curve))
        XCTAssertEqual(move(0.5, curve, playback: .record(["duration": .double(30)]))?.toValue as? Double, 200)
        XCTAssertEqual(progress.bounds.width, 200)
    }

    func testTheScrubberOfALinearBarSlidesInAFifthOfASecond() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 12, height: 6, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let picture = try XCTUnwrap(context.makeImage()), host = LoomLayer(), bar = LoomLinearBar()
        bar.attach(to: host)
        let scrubber = try XCTUnwrap(host.sublayers?.last)
        func move(_ fraction: CGFloat, _ curve: LoomCurve?) -> CABasicAnimation? {
            var style = Style()
            style.linear = .record(["scrubber": .string("dot")])
            bar.configure(style, theme: .light, fraction: fraction, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: curve, images: { _ in picture })
            return scrubber.animation(forKey: LoomLinearBar.positionKey) as? CABasicAnimation
        }
        XCTAssertNil(move(0.2, nil))
        XCTAssertEqual(scrubber.frame, CGRect(x: 34, y: 7, width: 12, height: 6))
        let slide = try XCTUnwrap(move(0.8, .spring(response: 0.5, bounce: 0)))
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue, CGPoint(x: 34, y: 7))
        XCTAssertEqual((slide.toValue as? NSValue)?.pointValue, CGPoint(x: 154, y: 7))
        XCTAssertEqual(slide.duration, 0.2)
        XCTAssertEqual(slide.timingFunction, CAMediaTimingFunction(name: .linear))
        XCTAssertNil(move(0.2, nil))
    }

    func testProgressLayersAreReleased() throws {
        weak var weakView: LoomView?
        weak var weakLayer: RadialProgressLayer?
        try autoreleasepool {
            let v = try view("""
            state s = "fetching"
            ZStack { RadialProgress(s, progress: 0.4).frame(width: 40, height: 40).id("r"); InfiniteProgress().frame(width: 20, height: 20) }
            """)
            let window = makeWindow(v)
            weakLayer = v.element(id: "r")?.renderObject as? RadialProgressLayer
            v.runtime.set("s", .string("remote"))
            v.updateNow()
            weakView = v
            window.contentView = nil
            window.close()
        }
        let deadline = Date().addingTimeInterval(5)
        while weakView != nil && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView)
        _ = weakLayer
    }

    func testRadialProgressSkipsSubpixelRingRedrawsUntilRest() throws {
        let v = try view("state p = 0.0\nZStack { RadialProgress(\"fetching\", progress: p).frame(width: 40, height: 40).color(\"#ffffff\").id(\"r\") }")
        let l = try XCTUnwrap(v.element(id: "r")?.renderObject as? RadialProgressLayer)
        v.runtime.set("p", .double(0.4)); v.updateNow()
        let track = try XCTUnwrap(l.model.ring.progressTrack)
        l.draw(at: track.start + track.duration * 0.001)
        XCTAssertEqual(l.arc.part, .ring(RadialRingKey(alpha: 1, progress: 0)))
        l.draw(at: track.start + track.duration * 0.5)
        guard case let .ring(mid)? = l.arc.part else { return XCTFail("no ring") }
        XCTAssertEqual(mid.progress, 0.2, accuracy: 0.001)
        l.tick(at: l.horizon)
        XCTAssertEqual(l.arc.part, .ring(RadialRingKey(alpha: 1, progress: 0.4)))
    }
}

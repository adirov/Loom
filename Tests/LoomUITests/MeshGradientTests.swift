import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class MeshGradientTests: XCTestCase {
    private static let colorSets: [[Int]] = [
        [0x568FD6, 0x626ED5, 0xA667D5, 0x7664DA],
        [0xACBD65, 0x459F8D, 0x53A4D1, 0x3E917A],
        [0xC0508D, 0xF09536, 0xCE5081, 0xFC7C4C],
        [0x18222C, 0x1D2935, 0x22303E, 0x263646],
    ]
    private static let base: [SIMD2<Float>] = [
        SIMD2(0.80, 0.10), SIMD2(0.60, 0.20), SIMD2(0.35, 0.25), SIMD2(0.25, 0.60),
        SIMD2(0.20, 0.90), SIMD2(0.40, 0.80), SIMD2(0.65, 0.75), SIMD2(0.75, 0.40),
    ]

    private static func rgb(_ hex: Int) -> SIMD3<Float> {
        SIMD3(Float((hex >> 16) & 0xFF) / 255, Float((hex >> 8) & 0xFF) / 255, Float(hex & 0xFF) / 255)
    }

    private static func gather(_ offset: Int) -> [SIMD2<Float>] {
        (0..<4).map { base[(2 * $0 + offset) % 8] }
    }

    private static func rgb2hsv(_ c: SIMD3<Float>) -> SIMD3<Float> {
        let k = SIMD4<Float>(0, -1.0 / 3, 2.0 / 3, -1)
        let s1: Float = c.z <= c.y ? 1 : 0
        let p = SIMD4<Float>(c.z, c.y, k.w, k.z) * (1 - s1) + SIMD4<Float>(c.y, c.z, k.x, k.y) * s1
        let s2: Float = p.x <= c.x ? 1 : 0
        let q = SIMD4<Float>(p.x, p.y, p.w, c.x) * (1 - s2) + SIMD4<Float>(c.x, p.y, p.z, p.x) * s2
        let d = q.x - min(q.w, q.y)
        let e: Float = 1e-10
        return SIMD3(abs(q.z + (q.w - q.y) / (6 * d + e)), d / (q.x + e), q.x)
    }

    private static func hsv2rgb(_ c: SIMD3<Float>) -> SIMD3<Float> {
        let k = SIMD4<Float>(1, 2.0 / 3, 1.0 / 3, 3)
        func fract(_ v: Float) -> Float { v - v.rounded(.down) }
        let p = SIMD3<Float>(abs(fract(c.x + k.x) * 6 - k.w), abs(fract(c.x + k.y) * 6 - k.w), abs(fract(c.x + k.z) * 6 - k.w))
        let clamped = SIMD3<Float>((p.x - k.x).clamped(0, 1), (p.y - k.x).clamped(0, 1), (p.z - k.x).clamped(0, 1))
        return c.z * (SIMD3<Float>(repeating: 1) * (1 - c.y) + clamped * c.y)
    }

    static func callBackground(uv: SIMD2<Float>, phase: Float, colors: [SIMD3<Float>], brightness: Float, saturation: Float, overlay: Float) -> SIMD3<Float> {
        let step = phase.rounded(.down)
        let f = phase - step
        let p0 = gather(Int(step)), p1 = gather(Int(step) + 1)
        let d = uv - 0.5
        let swirl = 0.35 * (d.x * d.x + d.y * d.y).squareRoot()
        let theta = swirl * swirl * 0.8 * 8
        let pixel = SIMD2<Float>((0.5 + d.x * cos(theta) - d.y * sin(theta)).clamped(0, 1), (0.5 + d.x * sin(theta) + d.y * cos(theta)).clamped(0, 1))
        var sum: Float = 0
        var out = SIMD3<Float>()
        for i in 0..<4 {
            let point = p0[i] * (1 - f) + p1[i] * f
            let delta = pixel - point
            var w = max(0, 0.92 - (delta.x * delta.x + delta.y * delta.y).squareRoot())
            w = w * w * w
            sum += w
            out += w * colors[i]
        }
        out /= max(sum, 0.00001)
        var hsv = rgb2hsv(out)
        hsv.z = (hsv.z * brightness).clamped(0, 1)
        hsv.y = (hsv.y * saturation).clamped(0, 1)
        out = hsv2rgb(hsv) + SIMD3(repeating: overlay)
        return SIMD3(min(out.x, 1), min(out.y, 1), min(out.z, 1))
    }

    private func hex(_ value: Int) -> Value {
        .string(String(format: "#%06X", value))
    }

    func testMeshGradientMatchesTheCallBackgroundShader() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 36
        var worst = 0
        for set in Self.colorSets {
            let colors = set.map(Self.rgb)
            for seconds: Float in [0, 0.5, 1, 2, 9.3] {
                let phase = (0.5 * seconds).truncatingRemainder(dividingBy: 8)
                for blurred in [false, true] {
                    let adjust: Value = blurred ? .list([.double(0.9), .double(1.1), .double(0.2)]) : .list([.double(1), .double(1), .double(0)])
                    let args: [Value] = set.map(hex) + [.double(0), adjust, .list([.double(-0.1), .double(-0.1), .double(1.2), .double(1.2)])]
                    let image = try XCTUnwrap(LoomShaders.renderImage("meshGradient", content: nil, size: CGSize(width: width, height: height), scale: 1, args: args, time: Double(0.5 * seconds)))
                    let pixels = bytes(image)
                    for y in stride(from: 0, to: height, by: 5) {
                        for x in stride(from: 0, to: width, by: 5) {
                            let uv = SIMD2<Float>(((Float(x) + 0.5) / Float(width) + 0.1) / 1.2, 1 - ((Float(y) + 0.5) / Float(height) + 0.1) / 1.2)
                            let want = Self.callBackground(uv: uv, phase: phase, colors: colors, brightness: blurred ? 0.9 : 1, saturation: blurred ? 1.1 : 1, overlay: blurred ? 0.2 : 0)
                            let i = (y * width + x) * 4
                            for (c, v) in [want.x, want.y, want.z].enumerated() {
                                worst = max(worst, abs(Int(pixels[i + c]) - Int((v * 255).rounded())))
                            }
                        }
                    }
                }
            }
        }
        XCTAssertLessThanOrEqual(worst, 2, "within 2/255 per channel of CallBackgroundLayer's fragment shader")
    }

    func testBlobMaskIsTwoTranslucentWavyDiscs() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let image = try XCTUnwrap(LoomShaders.renderImage("blob", content: nil, size: CGSize(width: 170, height: 170), scale: 1, args: [.string("#FFFFFF"), .list([.int(7)])], time: 1.3))
        let pixels = bytes(image)
        func alpha(_ x: Int, _ y: Int) -> Int { Int(pixels[(y * 170 + x) * 4 + 3]) }
        XCTAssertEqual(alpha(85, 85), Int((0.5775 * 255).rounded()), accuracy: 2, "both blobs cover the centre at 0.35 each")
        XCTAssertEqual(alpha(85 + 73, 85), Int((0.35 * 255).rounded()), accuracy: 2, "only the outer blob reaches 73 pt")
        XCTAssertEqual(alpha(85 + 82, 85), 0, "nothing past 0.45 + the wave amplitude")
        let other = bytes(try XCTUnwrap(LoomShaders.renderImage("blob", content: nil, size: CGSize(width: 170, height: 170), scale: 1, args: [.string("#FFFFFF"), .list([.int(7)])], time: 2.6)))
        XCTAssertNotEqual(pixels, other, "the outline waves over time")
        let again = bytes(try XCTUnwrap(LoomShaders.renderImage("blob", content: nil, size: CGSize(width: 170, height: 170), scale: 1, args: [.string("#FFFFFF"), .list([.int(7)])], time: 1.3)))
        XCTAssertEqual(pixels, again, "the same seed and time draw the same frame")
    }

    func testClockIntegratesSpeedWithADecayingBoost() {
        let clock = LoomShaderClock(.record(["speed": .double(0.5), "boost": .double(0.5), "boostDuration": .double(2), "key": .int(1)]))
        XCTAssertEqual(clock?.rate(sinceKick: nil), 0.5)
        XCTAssertEqual(clock?.rate(sinceKick: 0) ?? 0, 0.75, accuracy: 1e-9)
        XCTAssertEqual(clock?.rate(sinceKick: 1) ?? 0, 0.625, accuracy: 1e-3)
        XCTAssertEqual(clock?.rate(sinceKick: 2.5), 0.5)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testShaderClockAndArgumentTweenFollowTheCallBackgroundAnimation() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile("""
        state index = 0
        let sets = [["#568FD6", "#626ED5", "#A667D5", "#7664DA"], ["#ACBD65", "#459F8D", "#53A4D1", "#3E917A"], ["#C0508D", "#F09536", "#CE5081", "#FC7C4C"]]
        MetalView("meshGradient", sets[index][0], sets[index][1], sets[index][2], sets[index][3], 0, [1, 1, 0], [-0.1, -0.1, 1.2, 1.2],
                  animated: true, animatesArgs: true, clock: ["speed": 0.5, "boost": 0.5, "boostDuration": 2, "key": index])
            .frame(width: 40, height: 30).animation(duration: 0.3, curve: "easeInOut").id("bg")
        """, trust: .user)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 40, height: 30), trust: .user, rendersInitially: false)
        let window = makeWindow(frame: view.frame, style: [.titled])
        view.adoptBacking(of: window)
        window.contentView = view
        defer { window.close() }
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 30))
        let shader = try XCTUnwrap((view.element(id: "bg")?.renderObject as? LoomLayer)?.shader)
        for _ in 0..<30 { clock.advance() }
        var phase = shader.shaderTime
        XCTAssertEqual(phase, 0.5 * clock.time, accuracy: 0.02, "the phase advances half a step a second")
        let first = shader.args
        let target = LoomShaderState.pack(Self.colorSets[2].map(hex) + [0, [1, 1, 0], [-0.1, -0.1, 1.2, 1.2]], theme: view.theme)
        view.runtime.set("index", .int(2))
        var telegram = phase
        var acceleration: [Double] = []
        for frame in 0..<75 {
            clock.advance()
            let progress = min(1, Double(frame + 1) / 60)
            acceleration.append(1 - LoomCurve(kind: .timing("easeInOut"), duration: 1, delay: 0).progress(at: progress))
            telegram += (0.5 / 30) * (1 + 0.5 * acceleration.last!)
            if frame == 4 {
                let shown = shader.args
                let k = Float(LoomCurve(kind: .timing("easeInOut"), duration: 0.3, delay: 0).progress(at: 5.0 / 30))
                XCTAssertEqual(shown[0], first[0] + (target[0] - first[0]) * k, accuracy: 0.02, "colours cross-fade on the element's curve")
            }
        }
        phase = shader.shaderTime
        XCTAssertEqual(phase, telegram, accuracy: 0.02, "a state change boosts the phase like CallBackgroundLayer's phaseAcceleration")
        XCTAssertEqual(shader.args, target)
    }

    @MainActor private func windowed(_ document: Document, width: CGFloat, height: CGFloat, fps: Int) throws -> (LoomView, LoomTestAnimationClock, NSWindow) {
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: width, height: height), trust: .user, rendersInitially: false)
        let window = makeWindow(frame: view.frame, style: [.titled])
        view.adoptBacking(of: window)
        window.contentView = view
        return (view, try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: fps)), window)
    }

    @MainActor func testNamedClockIsSharedByAViewMountedLater() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile("""
        state second = false
        ZStack {
            MetalView("meshGradient", "red", "green", "blue", "white", animated: true, clock: ["speed": 0.5, "name": "call"]).frame(width: 20, height: 20).id("a")
            if second {
                MetalView("meshGradient", "red", "green", "blue", "white", 0, [0.9, 1.1, 0.2], animated: true, clock: ["speed": 0.5, "name": "call"]).frame(width: 20, height: 20).id("b")
            }
        }
        """, trust: .user)
        let (view, clock, window) = try windowed(document, width: 20, height: 20, fps: 30)
        defer { window.close() }
        for _ in 0..<30 { clock.advance() }
        view.runtime.set("second", .bool(true))
        for _ in 0..<3 { clock.advance() }
        let a = try XCTUnwrap((view.element(id: "a")?.renderObject as? LoomLayer)?.shader)
        let b = try XCTUnwrap((view.element(id: "b")?.renderObject as? LoomLayer)?.shader)
        XCTAssertGreaterThan(a.shaderTime, 0.5)
        XCTAssertEqual(a.shaderTime, b.shaderTime, "the copy mounted a second later shows the same phase")
    }

    @MainActor func testBlobMasksTheTintedCopy() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile("""
        ZStack {
            Rect().fill("#000000").frame(width: 200, height: 200)
            MetalView("meshGradient", "#FF0000", "#FF0000", "#FF0000", "#FF0000", 0, [1, 1, 0.2], animated: true, clock: ["speed": 0.5, "name": "call"])
                .frame(width: 200, height: 200)
                .mask { MetalView("blob", "#FFFFFF", [7], animated: true).frame(width: 170, height: 170) }
        }
        """, trust: .user)
        let (view, clock, window) = try windowed(document, width: 200, height: 200, fps: 60)
        defer { window.close() }
        for _ in 0..<4 { clock.advance() }
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        let pixels = bytes(image)
        let scale = image.width / 200
        func at(_ x: Int, _ y: Int) -> [UInt8] { let i = ((y * scale) * image.width + x * scale) * 4; return Array(pixels[i..<(i + 3)]) }
        XCTAssertGreaterThan(Int(at(100, 100)[0]), 100, "the copy shows through the blob")
        XCTAssertLessThan(Int(at(100, 100)[0]), 200, "at the blob's translucency")
        XCTAssertLessThan(Int(at(5, 5)[0]), 10, "nothing outside the blob")
    }
    #endif
}

private extension Float {
    func clamped(_ lo: Float, _ hi: Float) -> Float { Swift.min(Swift.max(self, lo), hi) }
}

@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
@testable import LoomCore
@_spi(LoomDesktop) import LoomUI
import XCTest

final class InstanceRecordTests: XCTestCase {
    private let shader = """
    shader halves \"\"\"
    LOOM_INSTANCE(halves) {
        return instance.uv.x < 0.5 && u.targetSize.x == u.size.x * u.scale ? half4(half3(instance.args.rgb), 1) * half(instance.opacity) : half4(0);
    }
    \"\"\"

    """

    private func shot(_ source: String, scale: Int = 1, trust: LoomTrust = .app, state: [String: Value] = [:]) throws -> Data {
        let screen = try Screen(document: LoomCompiler.compile(source, trust: trust), title: "", size: CGSize(width: 16, height: 16), state: state, trust: trust)
        let id = loom_image_create()
        defer { loom_image_close(id) }
        screen.images.host = { name, _ in
            guard name == "pair" else { return nil }
            let rgba: [UInt8] = [255, 0, 0, 255, 0, 0, 255, 255]
            XCTAssertTrue(loom_image_show(id, 2, 1, rgba, rgba.count))
            return HostPicture(id: id)
        }
        return try pictureData(screen, ["--scale", "\(scale)"])
    }

    func testCheckedInstancesTurnScaleAndClipTheirLocalCoordinates() throws {
        let source = shader + """
        MetalView("halves", instances: [
            ["x": 8, "y": 8, "width": 8, "height": 4, "rotation": 90, "scale": 1.5, "args": [1, 0, 0]],
            ["x": 2, "y": 16, "width": 8, "height": 6, "args": [0, 0, 1]]
        ]).frame(width: 16, height: 16)
        """
        let reference = ##"""
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 6, height: 6).offset(x: 5, y: 2)
            Rect().fill("#0000ff").frame(width: 2, height: 3).offset(x: 0, y: 13)
        }.frame(width: 16, height: 16)
        """##
        for scale in [1, 2] {
            let expected = try shot(reference, scale: scale)
            for trust in [LoomTrust.untrusted, .user, .app] {
                XCTAssertEqual(try shot(source, scale: scale, trust: trust), expected)
            }
        }
    }

    func testGridCellsSampleTheirOwnRegion() throws {
        let source = """
        MetalView("atlas", instances: [
            ["x": 4, "y": 8, "width": 8, "height": 16, "cell": 1],
            ["x": 12, "y": 8, "width": 8, "height": 16]
        ], textures: [["asset": "pair", "grid": [2, 1], "filter": "nearest"]]).frame(width: 16, height: 16)
        """
        let reference = ##"""
        HStack(spacing: 0) {
            Rect().fill("#0000ff").frame(width: 8, height: 16)
            Rect().fill("#ff0000").frame(width: 8, height: 16)
        }
        """##
        let expected = try shot(reference)
        XCTAssertEqual(try shot(source), expected)
        let tiles = """
        shader tiles \"\"\"
        LOOM_INSTANCE(tiles) {
            if (instance.cellRect.z != 0.5 || instance.cell + instance.index != 1.0) { return half4(0); }
            return inputs.sample0(instance.cellUV) * half(instance.opacity);
        }
        \"\"\"

        """
        XCTAssertEqual(try shot(tiles + source.replacingOccurrences(of: "atlas", with: "tiles")), expected)
    }

    func testInstanceLimitAppliesToRecordsFromState() throws {
        let source = shader + """
        state bars = []
        MetalView("halves", instances: bars).frame(width: 16, height: 16)
        """
        let bar: Value = ["x": 8, "y": 8, "width": 4, "height": 2, "args": [1, 0, 0]]
        let full = Array(repeating: bar, count: LoomShaderCode.maxInstances)
        let extra: [String: Value] = ["bars": .list(full + [bar])]
        let empty = try shot(source)
        let painted = try shot(source, trust: .untrusted, state: ["bars": .list(full)])
        XCTAssertNotEqual(painted, empty)
        XCTAssertEqual(try shot(source, trust: .user, state: extra), empty)
        XCTAssertEqual(try shot(source, state: extra), painted)
    }

    func testAtlasTintAndOpacityBlendInOrder() throws {
        let texture = try XCTUnwrap(InstanceTexture(width: 2, height: 1, bgra: [0, 0, 128, 128, 255, 0, 0, 255], columns: 2, linear: false))
        func picture(_ arguments: [SIMD4<Float>], _ records: [Value]) throws -> [UInt8] {
            let packed = LoomShaderInstanceSpec.pack(try records.map { try XCTUnwrap(LoomShaderInstanceSpec($0)) }, shown: [], atlas: LoomShaderAtlas(texture.grid))
            XCTAssertEqual(LoomShaderMachine.workload(packed, width: 2, height: 1, size: SIMD2(2, 1)).count, records.count)
            return InstanceRaster.draw(packed, width: 2, height: 1, size: CGSize(width: 2, height: 1), fragment: nil, texture: texture,
                                       inputs: [], arguments: arguments, time: 0, covers: true)
        }
        let one: Value = ["x": 0.5, "y": 0.5, "width": 1, "height": 1, "cell": 1], both: Value = ["x": 1, "y": 0.5, "width": 2, "height": 1, "opacity": 0.5]
        XCTAssertEqual(try picture([], [one, both]), [191, 0, 64, 255, 0, 0, 64, 64])
        XCTAssertEqual(try picture([SIMD4(0, 1, 0, 0.5)], [both]), [0, 32, 0, 32, 0, 32, 0, 32])
    }

    func testEveryPixelMatchesThePlainAlgorithm() throws {
        let width = 45, height = 34, size = CGSize(width: 30, height: 17), scale = SIMD2<Float>(1.5, 2), side = (width: 6, height: 5)
        let bgra = (0 ..< side.width * side.height * 4).map { UInt8($0 * 73 % 256) }
        let code = """
        shader mixed \"\"\"
        LOOM_INSTANCE(mixed) {
            if (instance.uv.x > 0.8) { return half4(instance.args); }
            return inputs.sample0(instance.cellUV) * half(instance.opacity * position.x / 20) + half4(instance.uv.y, instance.index, instance.cell, 0.2) * 0.1;
        }
        \"\"\"
        Rect()
        """
        let info = try XCTUnwrap(LoomShaderCode.shaders(in: try LoomCompiler.compile(code).meta).first), program = try XCTUnwrap(LoomShaderCode.program(info))
        for linear in [true, false] {
            let texture = try XCTUnwrap(InstanceTexture(width: side.width, height: side.height, bgra: bgra, columns: 2, linear: linear))
            func texel(_ x: Float, _ y: Float) -> SIMD4<Float> {
                let i = (min(side.height - 1, max(0, Int(y))) * side.width + min(side.width - 1, max(0, Int(x)))) * 4
                return SIMD4(Float(bgra[i + 2]), Float(bgra[i + 1]), Float(bgra[i]), Float(bgra[i + 3])) / 255
            }
            func sample(_ uv: SIMD2<Float>) -> SIMD4<Float> {
                let x = uv.clamped(lowerBound: .zero, upperBound: .one) * SIMD2(Float(side.width), Float(side.height))
                if !linear { return texel(x.x, x.y) }
                let from = (x - 0.5).rounded(.down), part = x - 0.5 - from
                let above = texel(from.x, from.y) * (1 - part.x) + texel(from.x + 1, from.y) * part.x
                let below = texel(from.x, from.y + 1) * (1 - part.x) + texel(from.x + 1, from.y + 1) * part.x
                return above * (1 - part.y) + below * part.y
            }
            for (shader, tint) in [(true, 0), (false, 0), (false, 0.5)] as [(Bool, Float)] {
                let single = shader ? try LoomShaderMachine(program) : nil
                single?.sampler = { _, uv, _ in sample(uv) }
                var packed = [Float]()
                var plain = [SIMD4<Float>](repeating: .zero, count: width * height)
                for i in 0 ..< 9 {
                    let n = Float(i)
                    let quad = (center: SIMD2(n * 3 + 1, 14 - n), size: SIMD2(4 + n, i == 4 ? -6 : 9.25), angle: n * 0.7, opacity: 1 - n / 12,
                                cellRect: texture.grid.rect(at: i % 2), args: SIMD4<Float>(i == 5 ? .nan : 2, 0.5, -1, 0.75))
                    packed += [quad.center.x, quad.center.y, quad.size.x, quad.size.y, 1, quad.angle, quad.opacity, n]
                    for v in [quad.cellRect, quad.args, .zero] { packed += [v.x, v.y, v.z, v.w] }
                    let c = cos(quad.angle), s = sin(quad.angle)
                    for y in 0 ..< height {
                        for x in 0 ..< width {
                            let point = SIMD2(Float(x) + 0.5, Float(y) + 0.5) / scale, d = point - quad.center
                            let uv = SIMD2(d.x * c + d.y * s, d.y * c - d.x * s) / quad.size + 0.5
                            guard uv.x >= 0, uv.x < 1, uv.y >= 0, uv.y < 1 else { continue }
                            let cell = quad.cellRect.lowHalf + uv * quad.cellRect.highHalf
                            var v = tint > 0 ? SIMD4(tint, 0.5 * tint, 0.25 * tint, tint) * sample(cell).w * quad.opacity : sample(cell) * quad.opacity
                            if let single {
                                single.set(.position, SIMD4(lowHalf: point, highHalf: .zero))
                                single.set(.instanceUV, SIMD4(lowHalf: uv, highHalf: .zero))
                                single.set(.instanceCellUV, SIMD4(lowHalf: cell, highHalf: .zero))
                                single.set(.instanceOpacity, SIMD4(quad.opacity, 0, 0, 0))
                                single.set(.instanceIndex, SIMD4(n, 0, 0, 0))
                                single.set(.instanceCell, SIMD4(n, 0, 0, 0))
                                single.set(.instanceArgs, quad.args)
                                v = single.run()
                            }
                            guard !v.x.isNaN else { continue }
                            v.clamp(lowerBound: .zero, upperBound: .one)
                            plain[y * width + x] = (v + plain[y * width + x] * (1 - v.w)).clamped(lowerBound: .zero, upperBound: .one)
                        }
                    }
                }
                XCTAssertGreaterThan(plain.filter { $0.w > 0 }.count, 300)
                var painted = [SIMD4<Float>](repeating: .zero, count: width * height)
                let fragment = shader ? try LoomShaderMachine(program) : nil
                XCTAssertTrue(LoomShaderMachine.drawRecords(packed, fragment: fragment, width: width, size: SIMD2(Float(size.width), Float(size.height)),
                                                            arguments: [SIMD4(1, 0.5, 0.25, tint)], time: 0, texture: texture.bgra, columns: texture.width,
                                                            linear: linear, allowNonFiniteArguments: true, into: &painted))
                XCTAssertEqual(painted, plain, "shader \(shader), linear \(linear), tint \(tint)")
            }
        }
    }

    func testBrightColorsClampBeforeTheNextInstanceBlends() throws {
        let source = """
        shader bright \"\"\"
        LOOM_INSTANCE(bright) { return instance.index == 0.0 ? half4(4, 0, 0, 1) : half4(0, 0, 0, 0.5); }
        \"\"\"
        MetalView("bright", instances: [["x": 8, "y": 8, "width": 16, "height": 16], ["x": 8, "y": 8, "width": 16, "height": 16]]).frame(width: 16, height: 16)
        """
        XCTAssertEqual(try shot(source), try shot(##"Rect().fill("#800000").frame(width: 16, height: 16)"##))
    }

    func testAShaderWithoutItsImageStillDraws() throws {
        let source = """
        shader framed \"\"\"
        LOOM_INSTANCE(framed) { return inputs.sample0(instance.cellUV) + half4(0, 0, 1, 1) * half(instance.cellRect.z); }
        \"\"\"
        MetalView("framed", instances: [["x": 8, "y": 8, "width": 16, "height": 16, "cell": 1]], textures: [["asset": "missing", "grid": [2, 1]]]).frame(width: 16, height: 16)
        """
        XCTAssertEqual(try shot(source), try shot(##"Rect().fill("#0000ff").frame(width: 16, height: 16)"##))
    }

    func testAShaderReadsTwoTexturesOfAnyKind() throws {
        func picture(_ textures: String) throws -> Data {
            try shot("""
            shader specks \"\"\"
            LOOM_INSTANCE(specks) { return half4(inputs.sample0(instance.uv).r, inputs.sample1(instance.uv).b, 0.0h, 1.0h); }
            \"\"\"
            MetalView("specks", instances: [["x": 8, "y": 8, "width": 16, "height": 16]], textures: [\(textures)]).frame(width: 16, height: 16)
            """)
        }
        func halves(_ left: String, _ right: String) throws -> Data {
            try shot("HStack(spacing: 0) { Rect().fill(\"\(left)\").frame(width: 8, height: 16) Rect().fill(\"\(right)\").frame(width: 8, height: 16) }")
        }
        let values = "[\"values\": [0, 1], \"width\": 2, \"height\": 1]"
        for pair in ["[\"asset\": \"pair\", \"filter\": \"nearest\"]", "[\"asset\": \"pair\", \"filter\": \"nearest\", \"wrap\": \"repeat\"]"] {
            XCTAssertEqual(try picture(values + ", " + pair), try halves("#000000", "#FFFF00"), pair)
            XCTAssertEqual(try picture(pair + ", " + pair), try halves("#FF0000", "#00FF00"), pair)
        }
        XCTAssertEqual(try picture("[\"element\": \"title\", \"wrap\": \"zero\"]"), try halves("#000000", "#000000"))
    }

    func testAListWithAPlaceShaderIsNotDrawnAsRecords() throws {
        let place = """
        shader spot \"\"\"
        LOOM_PLACE(spot) { return float4x4(float4(8, 8, 16, 0), float4(1, 0, 0, 1), float4(0), float4(1, 0, 0, 0)); }
        \"\"\"

        """
        let source = shader + place + """
        state bars = []
        MetalView("halves", instances: bars, place: "spot").frame(width: 16, height: 16)
        """
        let bars: [String: Value] = ["bars": [["x": 8, "y": 8, "width": 16, "height": 16, "args": [1, 0, 0]]]]
        XCTAssertEqual(try shot(source, state: bars), try shot(source))
    }

    func testEveryStillBatchDrawsInOneFrame() throws {
        let (fills, elements) = try batches(12, """
        LOOM_INSTANCE(solid) { return half4(half3(instance.args.rgb), 1); }
        """)
        for e in elements { XCTAssertEqual(try XCTUnwrap(try picture(fills, e, layers: 1)).width, 128) }
    }

    func testOverlappingAndCostlyBatchesLosePixelsBeforeTheyDisappear() throws {
        let (fills, elements) = try batches(3, """
        LOOM_INSTANCE(solid) {
            float sum = 0;
            for (int i = 0; i < 256; i++) { sum += sin(instance.uv.x * float(i)); }
            return half4(half3(instance.args.rgb), sum > 1000.0 ? 0 : 1);
        }
        """)
        let one = try XCTUnwrap(try picture(fills, elements[0], layers: 1)), many = try XCTUnwrap(try picture(fills, elements[1], layers: 40))
        XCTAssertLessThan(one.width, 128)
        XCTAssertLessThan(many.width, one.width)
        for shown in [one, many] {
            XCTAssertEqual(shown.bgra.count, shown.width * shown.width * 4)
            XCTAssertEqual(Array(shown.bgra.prefix(4)), [0, 0, 255, 255])
        }
        XCTAssertLessThan(try XCTUnwrap(try picture(fills, elements[2], layers: 1, moving: true)).width, one.width)
        XCTAssertEqual(try XCTUnwrap(try picture(fills, elements[0], layers: 1)).width, one.width)
    }

    func testManyMovingParticleListsTakeTurnsAndNeverDisappear() throws {
        let (fills, elements) = try batches(5, """
        LOOM_INSTANCE(solid) {
            float sum = 0;
            for (int i = 0; i < 48; i++) { sum += sin(instance.uv.x * float(i)); }
            return half4(half3(instance.args.rgb), sum > 1000.0 ? 0 : 1);
        }
        """)
        let arguments = ShaderArguments([], try Palette(file: nil, name: "Day"))
        func frame(_ turn: Int, lists: Range<Int>) throws -> [Int] {
            var redrawn: [Int] = []
            for list in lists {
                let items = (0 ..< 1000).compactMap { LoomShaderInstanceSpec(["x": .double(Double($0 % 40) * 10 + 5), "y": .double(Double($0 / 40) * 10 + 5), "width": 4, "height": 4, "args": [1, 0, 0]]) }
                let before = fills.computed
                let shown = fills.records("solid", targets: items, positions: items.map(\.values), asset: nil, image: nil, for: elements[list], size: CGSize(width: 400, height: 250),
                                          magnitude: 2, arguments: arguments, time: list < 4 ? Float(turn) : 0, moving: list < 4, turn: turn)
                XCTAssertTrue(try XCTUnwrap(shown.picture, "list \(list) in frame \(turn)").bgra.contains(255))
                if fills.computed > before { redrawn.append(list) }
                XCTAssertEqual(shown.waits, fills.computed == before && list < 4)
            }
            fills.finish(turn: turn - 1)
            return redrawn
        }
        XCTAssertEqual(try frame(1, lists: 0 ..< 5), [0, 1, 2, 3, 4])
        var counts = [Int](repeating: 0, count: 5)
        for turn in 2 ... 41 { for list in try frame(turn, lists: 0 ..< 5) { counts[list] += 1 } }
        XCTAssertEqual(counts[4], 0)
        XCTAssertLessThan(counts[0], 40)
        XCTAssertLessThanOrEqual(try XCTUnwrap(counts[..<4].max()) - (try XCTUnwrap(counts[..<4].min())), 1)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(counts[..<4].min()), 8)
        for turn in 42 ... 44 { _ = try frame(turn, lists: 0 ..< 1) }
        XCTAssertEqual(try frame(45, lists: 0 ..< 1), [0])
    }

    func testListsWithChangingTexturesTakeTurnsAndNeverDisappear() throws {
        let side = 1024, count = 5
        let (fills, elements) = try batches(count, "LOOM_INSTANCE(solid) { return half4(1); }")
        let arguments = ShaderArguments([], try Palette(file: nil, name: "Day")), asset = try XCTUnwrap(ShaderInstances.asset(["asset": "pair"]))
        let items = [try XCTUnwrap(LoomShaderInstanceSpec(["x": 4, "y": 4, "width": 8, "height": 8]))]
        let ids = elements.map { _ in loom_image_create() }
        defer { ids.forEach(loom_image_close) }
        for moving in [true, false] {
            var seen = [Int](repeating: 0, count: count)
            for frame in 1 ... 24 {
                let turn = moving ? frame : 24 + frame
                for list in 0 ..< count {
                    let rgba = [UInt8](repeating: UInt8(turn), count: side * side * 4)
                    XCTAssertTrue(loom_image_show(ids[list], UInt32(side), UInt32(side), rgba, rgba.count))
                    let shown = fills.records("atlas", targets: items, positions: items.map(\.values), asset: asset, image: InstanceImage(ids[list]), for: elements[list],
                                              size: CGSize(width: 8, height: 8), magnitude: 1, arguments: arguments, time: 0, moving: moving, turn: turn)
                    guard let picture = shown.picture else {
                        XCTAssertTrue(shown.waits)
                        XCTAssertEqual(turn, 1, "list \(list) is empty in frame \(turn), moving \(moving)")
                        continue
                    }
                    let drawn = Int(picture.bgra[(4 * 8 + 4) * 4 + 3])
                    XCTAssertEqual(shown.waits, drawn != turn)
                    XCTAssertLessThanOrEqual(turn - drawn, 2, "list \(list), moving \(moving)")
                    if drawn == turn { seen[list] += 1 }
                }
                fills.finish(turn: turn - 1)
            }
            XCTAssertLessThanOrEqual(try XCTUnwrap(seen.max()) - (try XCTUnwrap(seen.min())), 1)
        }
    }

    func testAShaderTooCostlyForOnePixelIsNotDrawn() throws {
        let loops = "for (int i = 0; i < 1024; i++) { for (int j = 0; j < 64; j++) {"
        let waves = (0 ..< 52).map { "float wave\($0)(float x) { float sum = 0; \(loops) \(String(repeating: $0 == 0 ? "sum = sin(x); " : "sum = wave\($0 - 1)(x); ", count: 16)) } } return sum; }" }.joined(separator: "\n")
        let wave = "float wave(float x) { float sum = 0; \(loops) sum += sin(x * float(i + j)); } } return sum; }"
        for (code, body) in [(wave, "for (int i = 0; i < 1024; i++) { sum += wave(float(i)); }"), (waves, "for (int i = 0; i < 0; i++) { sum += wave51(1); } sum += wave51(1);")] {
            let (fills, elements) = try batches(1, "\(code)\nLOOM_INSTANCE(solid) { float sum = 0; \(body) return half4(sum); }")
            XCTAssertNil(try picture(fills, elements[0], layers: 1), body)
            XCTAssertEqual(fills.computed, 0, body)
        }
    }

    private func batches(_ count: Int, _ code: String) throws -> (PortableFills, [Element]) {
        let source = "shader solid \"\"\"\n" + code + "\n\"\"\"\nVStack { for i in range(\(count)) key i { Rect().frame(width: 8, height: 8) } }"
        let palette = try Palette(file: nil, name: "Day"), images = try Images(icons: nil, media: nil)
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source, trust: .untrusted), measurer: Typesetter(palette: palette, images: images))
        _ = session.layout(in: CGSize(width: 100, height: 400))
        var elements: [Element] = []
        try XCTUnwrap(session.runtime.root).forEachDescendant { if $0.kind == .rect { elements.append($0) } }
        XCTAssertEqual(elements.count, count)
        return (PortableFills(session.runtime.document), elements)
    }

    private func picture(_ fills: PortableFills, _ e: Element, layers: Int, moving: Bool = false) throws -> (bgra: [UInt8], width: Int)? {
        let arguments = ShaderArguments([], try Palette(file: nil, name: "Day"))
        let record: Value = ["x": 64, "y": 64, "width": 128, "height": 128, "args": [1, 0, 0]]
        let items = Array(repeating: record, count: layers).compactMap { LoomShaderInstanceSpec($0) }
        return fills.records("solid", targets: items, positions: items.map(\.values), asset: nil, image: nil, for: e, size: CGSize(width: 128, height: 128),
                             magnitude: 1, arguments: arguments, time: 0, moving: moving, turn: 1).picture
    }

    func testTextureSamplingClampsAtTheEdgesAndRejectsOversizeInputs() throws {
        let texture = try XCTUnwrap(InstanceTexture(width: 2, height: 1, bgra: [0, 0, 255, 255, 255, 0, 0, 255]))
        func sample(_ uv: SIMD2<Float>) -> SIMD4<Float> {
            var color = [SIMD4<Float>.zero]
            let quad: [Float] = [0.5, 0.5, 1, 1, 1, 0, 1, 0, uv.x, uv.y, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
            XCTAssertTrue(LoomShaderMachine.drawRecords(quad, fragment: nil, width: 1, size: SIMD2(1, 1), arguments: [], time: 0,
                                                        texture: texture.bgra, columns: texture.width, linear: texture.linear, into: &color))
            return color[0]
        }
        XCTAssertEqual(sample(SIMD2(0.5, 0)), SIMD4(0.5, 0, 0.5, 1))
        XCTAssertEqual(sample(SIMD2(-10, 5)), SIMD4(1, 0, 0, 1))
        XCTAssertEqual(sample(SIMD2(.nan, 0)), .zero)
        XCTAssertFalse(InstanceTexture.accepts(width: Int.max, height: 1))
        XCTAssertFalse(InstanceTexture.accepts(width: 1024, height: 1025))
        XCTAssertNil(ShaderInstances.asset(["asset": "pair", "grid": [2, 0]]))
        XCTAssertNil(ShaderInstances.asset(["asset": "pair", "filter": "trilinear"]))
    }
}

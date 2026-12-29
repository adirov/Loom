import CLoomHost
import Foundation
import LoomCore

struct ShaderPicture {
    let bgra: [UInt8]
    let width: Int

    func blurred(_ pass: LoomShaderPass, width: Int, height: Int, size: CGSize) -> ShaderPicture? {
        let band = pass.within ?? .zero, values = [pass.radius, pass.radiusY, Float(pass.blurFlags), band.x, band.y, band.z, band.w]
        var out = [UInt8](repeating: 0, count: width * height * 4)
        guard loom_program_soften(Float(size.width), Float(size.height), values, values.count, UInt32(width), bgra, bgra.count, UInt32(self.width), &out, out.count) else { return nil }
        return ShaderPicture(bgra: out, width: width)
    }
}

final class DocumentShader {
    static let firstCode: UInt32 = 1 << 16
    static let mostWork = 2e7

    let id: UInt32
    let kind: LoomShaderKind
    let cost: Double
    private(set) var workDone = 0.0

    var isEffect: Bool { [.color, .distortion, .layer].contains(kind) }

    init?(_ info: LoomShaderInfo) {
        guard let program = LoomShaderCode.program(info) else {
            Log.note("shader \(info.name) is full Metal, which LoomDesktop doesn't draw")
            return nil
        }
        kind = program.kind
        do {
            let words = try program.hostWords()
            id = loom_program_load(words, words.count)
        } catch {
            Log.note("no drawing for shader \(info.name): \(error)")
            return nil
        }
        guard id > 0 else {
            Log.note("the host refused shader \(info.name)")
            return nil
        }
        cost = Double(loom_program_cost(id))
        guard cost <= Self.mostWork else {
            Log.note("shader \(info.name) needs too much work for one pixel")
            return nil
        }
    }

    func picture(width: Int, height: Int, size: CGSize, arguments: [SIMD4<Float>], time: Float, inputs: [BoundInput] = [], over before: ShaderPicture? = nil, rows: Range<Int>? = nil, covers: Bool = true) -> ShaderPicture? {
        for v in arguments { loom_shader_argument(v.x, v.y, v.z, v.w) }
        BoundInput.give(inputs)
        let rows = rows ?? 0..<height
        var bgra = [UInt8](repeating: 0, count: width * rows.count * 4)
        let below = before?.bgra ?? []
        guard loom_program_draw(id, time, Float(size.width), Float(size.height), UInt32(width), UInt32(height), UInt32(rows.lowerBound), below, below.count, UInt32(before?.width ?? 0), covers, &bgra, bgra.count) else { return nil }
        workDone = Double(loom_program_work_done(id, UInt32(width), UInt32(rows.count)))
        return ShaderPicture(bgra: bgra, width: width)
    }

    deinit { loom_program_close(id) }
}

final class DocumentShaders {
    let infos: [String: LoomShaderInfo]
    private var known: [String: DocumentShader?] = [:]

    init(_ document: Document) {
        infos = Dictionary(LoomShaderCode.shaders(in: document.meta).map { ($0.name, $0) }, uniquingKeysWith: { $1 })
    }

    subscript(_ name: String) -> DocumentShader? {
        if let found = known[name] { return found }
        guard let info = infos[name] else { return nil }
        let made = DocumentShader(info)
        known[name] = .some(made)
        return made
    }
}

import Foundation
import LoomCore

struct MetalGlassPathVerdicts<Path: Equatable> {
    static var limit: Int { 32 }

    private var kept: [(path: Path, rect: CGRect, scale: Double, fill: Bool, verdict: Bool)] = []

    mutating func fillable(_ path: Path, box: CGRect, scale: Double, elements: (Path) -> Int, steps: (Path, CGRect) -> [MetalGlassPathSDF.Step]) -> Bool {
        verdict(path, rect: box, scale: scale, fill: true) {
            elements(path) <= MetalGlassPathSDF.elementLimit && MetalGlassPathSDF.fillable(steps(path, box), scale: scale)
        }
    }

    mutating func buildable(_ path: Path, rect: CGRect, scale: Double, elements: (Path) -> Int, steps: (Path, CGRect) -> [MetalGlassPathSDF.Step]) -> Bool {
        guard let size = MetalGlassPathSDF.pixelSize(width: Double(rect.width), height: Double(rect.height), scale: scale) else { return true }
        return verdict(path, rect: rect, scale: scale, fill: false) {
            guard elements(path) <= MetalGlassPathSDF.elementLimit else { return false }
            let outline = steps(path, rect)
            return MetalGlassPathSDF.buildable(outline, width: size.width, height: size.height, scale: scale)
        }
    }

    private mutating func verdict(_ path: Path, rect: CGRect, scale: Double, fill: Bool, _ work: () -> Bool) -> Bool {
        if let known = kept.first(where: { $0.rect == rect && $0.scale == scale && $0.fill == fill && $0.path == path }) { return known.verdict }
        let verdict = work()
        if kept.count >= Self.limit { kept.removeFirst() }
        kept.append((path, rect, scale, fill, verdict))
        return verdict
    }
}

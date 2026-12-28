import LoomCore

public enum LoomSceneDocument {
    public static func hostsSeveralScenes(_ document: Document) -> Bool {
        var parents = [Int](repeating: -1, count: document.nodes.count)
        var scenes: [Int] = []
        for (i, n) in document.nodes.enumerated() {
            for c in n.children where c >= 0 && Int(c) < parents.count { parents[Int(c)] = i }
            if n.kind == .scene3D, n.props.contains(where: { $0.key == .scene3d }) { scenes.append(i) }
        }
        guard scenes.count == 1 else { return scenes.count > 1 }
        var p = parents[scenes[0]]
        var steps = 0
        while p >= 0, steps < parents.count {
            if [.forEach, .list, .hlist].contains(document.nodes[p].kind) { return true }
            p = parents[p]
            steps += 1
        }
        return false
    }

    public static func routesToNativeMetal(_ document: Document, nativeSceneAvailable: Bool) -> Bool {
        nativeSceneAvailable && !usesFiles(document)
    }

    static func usesFiles(_ document: Document) -> Bool {
        func needsFile(_ value: Value) -> Bool {
            if case let .record(record) = value { return record["kind"].map(needsFile) ?? false }
            return value.asString == "model" || value.asString == "emitter"
        }
        for node in document.nodes {
            for prop in node.props where prop.key == .node3d {
                switch prop.value {
                case let .constant(value): if needsFile(value) { return true }
                case let .expr(i) where document.exprs.indices.contains(Int(i)):
                    for case let .push(value) in document.exprs[Int(i)].code where needsFile(value) { return true }
                default: return true
                }
            }
        }
        return false
    }

    public static let legacyParticleSystems = 16

    public static func pluginEngine190Feature(_ document: Document) -> String? {
        var particleSystems = 0
        func unicode(_ v: Value?) -> Bool {
            guard let s = v?.asString else { return false }
            return !LoomGlyphScalars.extended(in: s).isEmpty
        }
        func glyphRecord(_ record: LoomRecord) -> String? {
            if record["materialColors"] != nil { return "Model .materialColors" }
            if record["kind"]?.asString == "particles" { particleSystems += 1 }
            if case let .record(p)? = record["particles"] {
                if unicode(p["glyphs"]) || unicode(p["splash"]) { return "Unicode glyphs in Particles3D" }
                if case let .record(splash)? = p["splash"], unicode(splash["glyphs"]) { return "Unicode glyphs in Particles3D" }
            }
            if case let .record(g)? = record["grass"], unicode(g["glyphs"]) { return "Unicode glyphs in GlyphGrass" }
            if case let .record(m)? = record["material"] {
                if unicode(m["alphabet"]) { return "Unicode glyphs in .material(.glyphs) or .material(.water)" }
                if case let .record(map)? = m["alphabets"] {
                    for key in map.keys {
                        if unicode(map[key]) { return "Unicode glyphs in .glyphs(alphabets:)" }
                        if case let .record(variant)? = map[key], unicode(variant["alphabet"]) { return "Unicode glyphs in .glyphs(alphabets:)" }
                    }
                }
            }
            return nil
        }
        for node in document.nodes {
            for prop in node.props where prop.key == .node3d {
                switch prop.value {
                case let .constant(.record(record)):
                    if let feature = glyphRecord(record) { return feature }
                case .constant, .binding, .action:
                    continue
                case let .expr(index):
                    guard document.exprs.indices.contains(Int(index)) else { continue }
                    var particles = false
                    for instruction in document.exprs[Int(index)].code {
                        switch instruction {
                        case let .makeRecord(literal):
                            if literal.keys.contains("materialColors") { return "Model .materialColors" }
                        case let .push(value):
                            if value.asString == "particles" { particles = true }
                            if unicode(value) { return "Unicode glyphs in a 3D node" }
                            if case let .record(record) = value, let feature = glyphRecord(record) { return feature }
                        default:
                            continue
                        }
                    }
                    if particles { particleSystems += 1 }
                }
            }
        }
        if particleSystems > legacyParticleSystems { return "more than \(legacyParticleSystems) Particles3D systems in one document" }
        return nil
    }
}

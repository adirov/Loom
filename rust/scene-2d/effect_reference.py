def extend(code, source, portable):
    host = "typealias V2 = SIMD2<Float>\n"
    host += portable("PhysicsEffects", "public struct P2ParticleSample", "public struct P2LetterTransform")
    host += portable("Particles")
    host += "enum Confetti {\n" + portable("Confetti", "    static func burst(", "    static func palette") + "}\n"
    host += portable("Camera2D", "struct P2CameraView:", "extension LoomPhysicsSimulation")
    host += "enum P2Letters {\n" + portable("Letters", "    static let snapSeconds", "    static let timeout") + portable("Letters", "    enum SnapStep", "    struct Motion") + portable("Letters", "    static func snapStep", "    static func snapPose") + "}\n"
    cases = r"""
    case "n":
        switch P2Letters.snapStep(started:d(0),clock:d(1)) {
        case .active(let left): return String(Double(left).bitPattern)
        case .finished: return "-"
        }
    case "v":
        let q=CGPoint(x:d(5),y:d(6)), v=P2CameraView(center:CGPoint(x:d(0),y:d(1)),size:CGSize(width:d(2),height:d(3)),zoom:f(4))
        let shown=v.shown(V2(Float(q.x),Float(q.y)))
        let pts=[v.offset,v.contentOrigin,v.content(q)].flatMap{ [Double($0.x).bitPattern,Double($0.y).bitPattern] }
        return ([rect(v.visible)] + pts.map(String.init) + [String(shown.x.bitPattern),String(shown.y.bitPattern)]).joined(separator:" ")
    case "e":
        let p=P2Particles(limit:300)
        var rng=UInt64(bitPattern:Int64(a[0]))
        func random()->Float { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; return Float(rng % 10000)/10000 }
        p.spawn(a[1],colors:[],random:random){ _ in a[2]==1 ? Confetti.burst(x:3,y:4,power:900,random:random) : Confetti.confetti(width:810,random:random) }
        for _ in 0..<a[3]{p.step(f(4),gravity:V2(2,700),floor:500)}
        var result=[String(p.count)]
        for i in 0..<p.count {
            let t=p.sample(i)
            result += [t.px,t.py,t.axx,t.axy,t.ayx,t.ayy,t.alpha,p.vx[i],p.vy[i],p.life[i]].map { String($0.bitPattern) }
            result += [String(t.rgb),String(t.shape)]
        }
        return result.joined(separator:" ")
"""
    return code.replace("func answer(",host+"\nfunc answer(").replace('    case "r":',cases+'    case "r":')

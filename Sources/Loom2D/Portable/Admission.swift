import LoomSIMD

let p2MaxMagnitude: Float = 1e12
let p2MaxWorkers = 64

func p2Valid(_ x: Float) -> Bool { abs(x) <= p2MaxMagnitude }
func p2Valid(_ v: V2) -> Bool { all(simd_abs(v) .<= V2(repeating: p2MaxMagnitude)) }

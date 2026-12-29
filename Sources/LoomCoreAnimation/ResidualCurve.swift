import CLoomBridge

package enum LoomResidualCurve {
    package static func spring(mass m: Double, stiffness k: Double, damping c: Double, velocity v0: Double, at t: Double) -> Double {
        loom_clock_residual(m, k, c, v0, t)
    }

    package static func remaining(omega: Double, damping: Double, velocity: Double = 0, at time: Double) -> Double {
        loom_clock_remaining(omega, damping, velocity, time)
    }
}

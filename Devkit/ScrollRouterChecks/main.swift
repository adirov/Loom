import CLoomBridge
import Foundation

private typealias Sample = (id: String, row: LoomChainTarget)
private typealias Response = (lockedAxis: ScrollAxis, steps: [(targetID: String, newOffset: Double, consumed: Double)], unconsumed: Double)

private func sample(id: String, axis: ScrollAxis, offset: Double, maxOffset: Double) -> Sample {
    (id, LoomChainTarget(offset: offset, limit: maxOffset, consumed: 0, horizontal: axis == .horizontal, redirects: false, mirrored: false))
}

private extension ScrollRouter where ID == String {
    mutating func route(chain: [Sample], dx: Double, dy: Double, precise: Bool, time: Double) -> Response {
        var rows = chain.map(\.row)
        let result = route(&rows, dx: dx, dy: dy, precise: precise, time: time) { chain[$0].id }
        let steps = rows.indices.filter { rows[$0].consumed != 0 }.map { (chain[$0].id, rows[$0].offset, rows[$0].consumed) }
        return (result.horizontal ? .horizontal : .vertical, steps, result.remaining)
    }
}

private struct CaseResult {
    let name: String
    var passed = true
    var failures: [String] = []

    mutating func check(_ condition: Bool, _ message: String) {
        if !condition {
            passed = false
            failures.append(message)
        }
    }

    mutating func checkApprox(_ actual: Double, _ expected: Double, tol: Double = 1e-6, _ label: String) {
        check(abs(actual - expected) <= tol, "\(label): expected \(expected), got \(actual)")
    }
}

private func checkAxisLockAndDiagonal() -> CaseResult {
    var r = CaseResult(name: "axis_lock_diagonal")
    var router = ScrollRouter<String>()
    var chain = [
        sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 300),
        sample(id: "feed", axis: .vertical, offset: 0, maxOffset: 1000),
    ]

    // Start precise horizontal gesture on tab strip
    let s1 = router.route(chain: chain, dx: -30, dy: -5, precise: true, time: 0.0)
    r.check(s1.lockedAxis == .horizontal, "expected initial horizontal lock")
    r.check(s1.steps.first?.targetID == "tabs", "expected tabs to scroll")
    r.checkApprox(s1.steps.first?.newOffset ?? -1, 30, "tabs offset after first step")

    // Diagonal follow-up with larger |dy| must stay locked to horizontal
    chain[0].row.offset = 30
    let s2 = router.route(chain: chain, dx: -10, dy: -40, precise: true, time: 0.016)
    r.check(s2.lockedAxis == .horizontal, "expected axis lock to stay horizontal during gesture")
    r.check(s2.steps.first?.targetID == "tabs", "expected tabs to remain owner")
    r.checkApprox(s2.steps.first?.newOffset ?? -1, 40, "tabs offset after locked diagonal step")

    // After timeout, a new vertical gesture switches cleanly to feed
    let s3 = router.route(chain: chain, dx: -2, dy: -50, precise: true, time: 0.5)
    r.check(s3.lockedAxis == .vertical, "expected vertical lock after gesture timeout")
    r.check(s3.steps.first?.targetID == "feed", "expected feed to scroll")
    return r
}

private func checkGestureStartsWithoutOverflow() -> CaseResult {
    var r = CaseResult(name: "gesture_starts_without_overflow")
    var router = ScrollRouter<String>()
    let tabs = sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 0)
    let list = sample(id: "list", axis: .vertical, offset: 30, maxOffset: 500)
    let across = router.route(chain: [tabs, list], dx: -8, dy: 0, precise: true, time: 0)
    r.check(across.steps.isEmpty && across.unconsumed == 8, "fitting tabs leave horizontal movement unused")
    r.check(router.lockedAxis == nil && router.ownerID == nil, "fitting tabs cannot capture a gesture")
    let down = router.route(chain: [tabs, list], dx: -1, dy: -12, precise: true, time: 0.016)
    r.check(router.ownerID == "list" && down.steps.first?.newOffset == 42, "the list takes the first vertical movement")

    let strip = sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 150)
    _ = router.route(chain: [strip], dx: 0, dy: -6, precise: true, time: 1)
    let sideways = router.route(chain: [strip], dx: -9, dy: 0, precise: true, time: 1.016)
    r.check(router.ownerID == "tabs" && sideways.steps.first?.newOffset == 9, "a missing vertical target cannot block the strip")

    _ = router.route(chain: [strip, list], dx: 8, dy: 0, precise: true, time: 2)
    let reverse = router.route(chain: [strip, list], dx: -5, dy: -20, precise: true, time: 2.016)
    r.check(router.ownerID == "tabs" && reverse.steps.first?.newOffset == 5, "an overflowing strip at its edge keeps the axis")
    return r
}

private func checkDefaultStripWheel() -> CaseResult {
    var r = CaseResult(name: "default_strip_wheel")
    var router = ScrollRouter<String>()
    var strip = sample(id: "strip", axis: .horizontal, offset: 0, maxOffset: 80)
    strip.row.redirects = true
    let list = sample(id: "list", axis: .vertical, offset: 0, maxOffset: 500)
    let wheel = router.route(chain: [strip, list], dx: 0, dy: -40, precise: false, time: 0)
    r.check(wheel.steps.count == 1 && wheel.steps.first?.targetID == "strip", "the strip takes the wheel")
    r.checkApprox(wheel.steps.first?.newOffset ?? -1, 40, "wheel moves the strip")
    strip.row.offset = 40
    let diagonal = router.route(chain: [strip], dx: 50, dy: -10, precise: true, time: 1)
    r.checkApprox(diagonal.steps.first?.newOffset ?? -1, 50, "vertical delta takes precedence")
    strip.row.offset = 50
    let edge = router.route(chain: [strip, list], dx: 0, dy: -70, precise: true, time: 1.01)
    r.check(edge.steps.count == 1 && edge.steps.first?.newOffset == 80, "no spill into the list")
    strip.row.offset = 80
    let reverse = router.route(chain: [strip], dx: 20, dy: 0, precise: true, time: 1.02)
    r.checkApprox(reverse.steps.first?.newOffset ?? -1, 60, "horizontal delta still works")

    var inner = sample(id: "inner", axis: .horizontal, offset: 0, maxOffset: 80)
    inner.row.redirects = true
    strip.row.offset = 60
    let nested = router.route(chain: [inner, strip], dx: 0, dy: 10, precise: true, time: 1.03)
    r.check(nested.steps.first?.targetID == "strip" && nested.steps.first?.newOffset == 50, "the outer strip keeps its gesture")

    var fitting = sample(id: "strip", axis: .horizontal, offset: 0, maxOffset: 0)
    fitting.row.redirects = true
    let start = router.route(chain: [fitting, list], dx: 0, dy: -10, precise: true, time: 2)
    r.check(start.steps.first?.targetID == "list", "a fitting strip yields to its list")
    let continued = router.route(chain: [strip, list], dx: 0, dy: -10, precise: true, time: 2.01)
    r.check(continued.steps.first?.targetID == "list", "the captured list keeps the gesture")
    return r
}

private func checkRemoval(_ axis: ScrollAxis) -> CaseResult {
    let strip = axis == .horizontal
    var r = CaseResult(name: strip ? "removed_wheel_strip_handoff" : "removed_child_and_reset")
    var router = ScrollRouter<String>()
    var child = sample(id: "child", axis: axis, offset: 0, maxOffset: strip ? 100 : 200)
    var parent = sample(id: "parent", axis: axis, offset: strip ? 10 : 0, maxOffset: strip ? 200 : 800)
    child.row.redirects = strip
    parent.row.redirects = strip
    var rest = [parent]
    if strip { rest.append(sample(id: "list", axis: .vertical, offset: 0, maxOffset: 500)) }
    let initial = router.route(chain: [child] + rest, dx: 0, dy: -20, precise: true, time: 0)
    r.check(initial.steps.first?.targetID == "child" && router.ownerID == "child", "child should capture the wheel")
    let next = router.route(chain: rest, dx: 0, dy: -30, precise: true, time: 0.016)
    r.check(next.lockedAxis == axis, "the gesture keeps its axis")
    r.check(next.steps.count == 1 && next.steps.first?.targetID == "parent", "parent should receive the first wheel event after removal")
    r.checkApprox(next.steps.first?.newOffset ?? -1, parent.row.offset + 30, "parent offset")
    r.checkApprox(next.steps.first?.consumed ?? -1, 30, "parent consumption")
    r.check(router.ownerID == "parent", "capture should transfer to parent")
    router.reset()
    r.check(router.lockedAxis == nil && router.ownerID == nil && router.lastEventTime == nil, "reset must clear capture state")
    return r
}

private func handoff(from offset: Double, outer: Double, dy: Double, precise: Bool) -> Response {
    var router = ScrollRouter<String>()
    let chain = [
        sample(id: "inner", axis: .vertical, offset: offset, maxOffset: 100),
        sample(id: "outer", axis: .vertical, offset: outer, maxOffset: 500),
    ]
    return router.route(chain: chain, dx: 0, dy: dy, precise: precise, time: 0)
}

private func checkParentHandoffNoDoubling() -> CaseResult {
    var r = CaseResult(name: "parent_handoff_no_doubling")
    let res = handoff(from: 80, outer: 10, dy: -50, precise: false)
    r.check(res.steps.count == 2, "expected 2 handoff steps, got \(res.steps.count)")
    r.check(res.steps[0].targetID == "inner" && res.steps[0].newOffset == 100, "inner should clamp at 100")
    r.checkApprox(res.steps[0].consumed, 20, "inner consumed")
    r.check(res.steps[1].targetID == "outer" && res.steps[1].newOffset == 40, "outer should receive exact remainder")
    r.checkApprox(res.steps[1].consumed, 30, "outer consumed")
    let totalConsumed = res.steps.reduce(0.0) { $0 + $1.consumed }
    r.checkApprox(totalConsumed, 50, "total consumed must not double momentum")
    r.checkApprox(res.unconsumed, 0, "no unconsumed remainder expected")
    return r
}

private func checkShrunkTargetHandoff() -> CaseResult {
    var r = CaseResult(name: "shrunk_target_does_not_inflate_handoff")
    let res = handoff(from: 120, outer: 0, dy: -10, precise: true)
    r.check(res.steps.count == 1, "expected only outer step, got \(res.steps.count)")
    r.check(res.steps.first?.targetID == "outer", "expected outer target")
    r.checkApprox(res.steps.first?.newOffset ?? -1, 10, "outer should receive exactly 10")
    r.checkApprox(res.steps.first?.consumed ?? -1, 10, "outer consumed should be exactly 10")
    r.checkApprox(res.unconsumed, 0, "no unconsumed remainder expected")
    return r
}

private func checkLostHorizontalOwner() -> CaseResult {
    var r = CaseResult(name: "lost_horizontal_owner")
    let tabs = sample(id: "tabs", axis: .horizontal, offset: 40, maxOffset: 300)
    let fitting = sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 0)
    let pager = sample(id: "pager", axis: .horizontal, offset: 0, maxOffset: 400)
    let list = sample(id: "list", axis: .vertical, offset: 40, maxOffset: 500)

    for (name, rest) in [("removed", [list]), ("fitting", [fitting, list]), ("removed over pages", [list, pager]), ("fitting over pages", [fitting, list, pager])] {
        var router = ScrollRouter<String>()
        _ = router.route(chain: [tabs] + rest.filter { $0.id != "tabs" }, dx: -8, dy: 0, precise: true, time: 0)
        r.check(router.ownerID == "tabs" && router.lockedAxis == .horizontal, "\(name): the tabs take the gesture")
        var moved = list
        for step in 1...3 {
            let result = router.route(chain: rest.map { $0.id == "list" ? moved : $0 }, dx: -1, dy: -12, precise: true, time: Double(step) * 0.016)
            r.check(result.steps.count == 1 && result.steps.first?.targetID == "list" && router.ownerID == "list", "\(name): the list takes step \(step)")
            moved.row.offset = result.steps.first?.newOffset ?? moved.row.offset
        }
        r.checkApprox(moved.row.offset, 76, "\(name): list offset")
    }

    var sideways = ScrollRouter<String>()
    _ = sideways.route(chain: [tabs, list, pager], dx: -8, dy: 0, precise: true, time: 0)
    let page = sideways.route(chain: [list, pager], dx: -9, dy: -4, precise: true, time: 0.016)
    r.check(page.steps.first?.targetID == "pager" && sideways.ownerID == "pager", "sideways movement goes on in the pages")

    var edge = ScrollRouter<String>()
    _ = edge.route(chain: [sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 300), list], dx: 8, dy: 0, precise: true, time: 0)
    r.check(edge.lockedAxis == .horizontal && edge.ownerID == nil, "tabs at their edge keep the axis without moving")
    let freed = edge.route(chain: [list], dx: 0, dy: -12, precise: true, time: 0.016)
    r.check(freed.steps.first?.targetID == "list", "removing the tabs at their edge frees the axis")
    return r
}

private func checkLostVerticalOwner() -> CaseResult {
    var r = CaseResult(name: "lost_vertical_owner")
    let inner = sample(id: "inner", axis: .vertical, offset: 0, maxOffset: 100)
    let outer = sample(id: "outer", axis: .vertical, offset: 0, maxOffset: 500)
    let tabs = sample(id: "tabs", axis: .horizontal, offset: 0, maxOffset: 300)

    var nested = ScrollRouter<String>()
    _ = nested.route(chain: [inner, outer, tabs], dx: 0, dy: -12, precise: true, time: 0)
    let drift = nested.route(chain: [outer, tabs], dx: -3, dy: -2, precise: true, time: 0.016)
    r.check(drift.steps.count == 1 && drift.steps.first?.targetID == "outer" && drift.steps.first?.newOffset == 2, "the outer list goes on through sideways drift")

    var router = ScrollRouter<String>()
    _ = router.route(chain: [inner, tabs], dx: 0, dy: -12, precise: true, time: 0)
    let sideways = router.route(chain: [tabs], dx: -9, dy: -1, precise: true, time: 0.016)
    r.check(sideways.steps.first?.targetID == "tabs" && router.lockedAxis == .horizontal, "the tabs take the sideways movement")

    let short = sample(id: "short", axis: .vertical, offset: 0, maxOffset: 0)
    var elastic = ScrollRouter<String>()
    elastic.hold("short", along: .vertical, at: 0)
    let returned = elastic.route(chain: [short, tabs], dx: -6, dy: -1, precise: true, time: 0.016)
    r.check(returned.steps.isEmpty && elastic.lockedAxis == .vertical && elastic.ownerID == "short", "a short list that was stretched keeps its gesture")
    return r
}

private func checkReplayWithResizesAndRemovals() -> CaseResult {
    var r = CaseResult(name: "replay_resizes_and_removals")
    for scale in [1.0, 2.0] {
        var router = ScrollRouter<String>()
        var offsets = ["tabs": 0.0, "list": 0.0]
        var expected = offsets
        var times: [Double] = []
        var wrongOwners = 0, wrongOffsets = 0, requests = 0, expectedRequests = 0
        times.reserveCapacity(10_000)
        for i in 0..<10_000 {
            let gesture = i / 10, step = i % 10
            let lost = step >= 4 && gesture % 3 != 0
            let removed = lost && gesture % 3 == 1
            let forward = gesture % 20 < 10
            if step == 4, lost { offsets["tabs"] = 0; expected["tabs"] = 0 }
            var chain = [sample(id: "list", axis: .vertical, offset: offsets["list"]!, maxOffset: 200)]
            if !removed { chain.insert(sample(id: "tabs", axis: .horizontal, offset: offsets["tabs"]!, maxOffset: lost ? 0 : 5_000), at: 0) }
            let dx = step < 4 ? -8 / scale : -1 / scale
            let dy = step < 4 ? -1 / scale : (forward ? -12 : 12) / scale
            let time = Double(gesture) + Double(step) * 0.016
            let start = DispatchTime.now().uptimeNanoseconds
            let result = router.route(chain: chain, dx: dx, dy: dy, precise: true, time: time)
            times.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000)
            let owner = lost ? "list" : "tabs"
            let limit = lost ? 200.0 : 5_000
            let before = expected[owner]!
            expected[owner] = min(max(0, before - (lost ? dy : dx)), limit)
            if owner == "list", before < limit, expected[owner] == limit { expectedRequests += 1 }
            for change in result.steps {
                if change.targetID == "list", offsets["list"]! < 200, change.newOffset == 200 { requests += 1 }
                offsets[change.targetID] = change.newOffset
            }
            if expected[owner] != before, result.steps.map(\.targetID) != [owner] || router.ownerID != owner { wrongOwners += 1 }
            if expected.contains(where: { abs($0.value - offsets[$0.key]!) > 1 }) { wrongOffsets += 1 }
        }
        times.sort()
        let p95 = times[Int(Double(times.count - 1) * 0.95)]
        r.check(wrongOwners == 0, "\(Int(scale))x: \(wrongOwners) events have the wrong owner")
        r.check(wrongOffsets == 0, "\(Int(scale))x: \(wrongOffsets) events are more than a pixel off")
        r.check(expectedRequests > 0 && requests == expectedRequests, "\(Int(scale))x: \(requests) end-of-list requests instead of \(expectedRequests)")
        r.check(p95 < 1, String(format: "p95 routing %.4f ms must be < 1.0 ms", p95))
        print(String(format: "  %.0fx: 10,000 events with resizes and removals, %d wrong owners, %d wrong offsets, p95=%.6f ms", scale, wrongOwners, wrongOffsets, p95))
    }
    return r
}

private func checkPaginationAndPaging() -> CaseResult {
    var r = CaseResult(name: "pagination_and_paging")
    r.checkApprox(loom_chain_page(0, 1000, 500, 1), 450, "page down")
    r.checkApprox(loom_chain_page(100, 1000, 500, -1), 0, "page up clamps at 0")
    r.checkApprox(loom_chain_page(800, 1000, 500, 1), 1000, "page down clamps at max")
    return r
}

private func checkHighVolumeReplayLatency() -> CaseResult {
    var r = CaseResult(name: "replay_10000_events")
    var router = ScrollRouter<String>()
    var innerOffset = 0.0
    var outerOffset = 0.0
    var maxStepNs: UInt64 = 0
    var times: [Double] = []
    times.reserveCapacity(10_000)

    for i in 0..<10_000 {
        let t = Double(i) * 0.008
        let dy = (i % 50 < 25) ? -12.0 : 12.0
        let chain = [
            sample(id: "inner", axis: .vertical, offset: innerOffset, maxOffset: 200),
            sample(id: "outer", axis: .vertical, offset: outerOffset, maxOffset: 2000),
        ]
        let t0 = DispatchTime.now().uptimeNanoseconds
        let res = router.route(chain: chain, dx: -1.0, dy: dy, precise: true, time: t)
        let dt = DispatchTime.now().uptimeNanoseconds - t0
        if dt > maxStepNs { maxStepNs = dt }
        times.append(Double(dt) / 1_000_000.0)
        for step in res.steps {
            if step.targetID == "inner" { innerOffset = step.newOffset }
            if step.targetID == "outer" { outerOffset = step.newOffset }
        }
    }

    times.sort()
    let p95 = times[Int(Double(times.count - 1) * 0.95)]
    r.check(p95 < 1.0, String(format: "p95 routing %.4f ms must be < 1.0 ms", p95))
    r.check(innerOffset.isFinite && outerOffset.isFinite, "offsets remained finite")
    print(String(format: "  10,000 events p95=%.4f ms max=%.4f ms", p95, Double(maxStepNs) / 1_000_000.0))
    return r
}

private let results = [
    checkAxisLockAndDiagonal(),
    checkGestureStartsWithoutOverflow(),
    checkDefaultStripWheel(),
    checkRemoval(.horizontal),
    checkParentHandoffNoDoubling(),
    checkShrunkTargetHandoff(),
    checkRemoval(.vertical),
    checkLostHorizontalOwner(),
    checkLostVerticalOwner(),
    checkReplayWithResizesAndRemovals(),
    checkPaginationAndPaging(),
    checkHighVolumeReplayLatency(),
]

var failed = 0
for res in results {
    if res.passed {
        print("PASS \(res.name)")
    } else {
        print("FAIL \(res.name)")
        for f in res.failures {
            print("  - \(f)")
        }
        failed += 1
    }
}
print("Summary: \(results.count - failed)/\(results.count) cases passed, \(failed) failing.")
exit(failed == 0 ? 0 : 1)

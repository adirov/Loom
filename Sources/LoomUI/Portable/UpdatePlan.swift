import Foundation
import LoomCore

extension UpdateResult {
    var isEmpty: Bool { !needsLayout && changed.isEmpty && removed.isEmpty && lazyRowMoves.isEmpty }

    mutating func merge(_ later: UpdateResult) {
        changed += later.changed
        removed += later.removed
        formerChildren += later.formerChildren
        realizedRows += later.realizedRows
        lazyRowMoves += later.lazyRowMoves
        needsLayout = needsLayout || later.needsLayout
        animation = max(animation, later.animation)
        animationCurve = later.animationCurve ?? animationCurve
    }
}

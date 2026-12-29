import Foundation
import LoomCore

extension UpdateResult {
    var isEmpty: Bool { !needsLayout && changed.isEmpty && removed.isEmpty && lazyRowMoves.isEmpty }
}

import CLoomBridge
import Foundation
import LoomCore

public enum LoomLazyTextFindPlan {
    public static let defaultBatchRows = 8, rowBudgetSeconds: Double = 0.008, maxProjectedElements = 2048

    public static func shouldStopForDeadline(processed: Int, first: Int, now: Double, deadline: Double) -> Bool {
        loomRustControls ? loom_find_pause(processed, first, now, deadline) : processed > first && now >= deadline
    }

    public static func matchesSearch(searchID: UUID, requestedID: UUID) -> Bool {
        searchID == requestedID
    }
}

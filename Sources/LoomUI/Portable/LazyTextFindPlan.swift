import Foundation

public enum LoomLazyTextFindPlan {
    public static let defaultBatchRows = 8, rowBudgetSeconds: Double = 0.008, maxProjectedElements = 2048

    public static func matchesSearch(searchID: UUID, requestedID: UUID) -> Bool { searchID == requestedID }
}

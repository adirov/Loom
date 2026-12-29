import Foundation

protocol LoomGlassTierMember: AnyObject {
    var spacing: CGFloat { get }
}

final class LoomGlassTierPool<Tier: LoomGlassTierMember> {
    private var tiers: [Tier] = []

    var count: Int { tiers.count }

    func acquire(existingCount: Int, spacing: CGFloat, make: () -> Tier?) -> Tier? {
        guard LoomGlassTierLayoutPlan.canAllocateTier(existingCount: existingCount) else { return nil }
        if let index = tiers.lastIndex(where: { $0.spacing == spacing }) {
            return tiers.remove(at: index)
        }
        return make()
    }

    @discardableResult
    func recycle(_ tier: Tier) -> Bool {
        guard LoomGlassTierLayoutPlan.shouldPoolTier(poolCount: tiers.count) else { return false }
        tiers.append(tier)
        return true
    }
}

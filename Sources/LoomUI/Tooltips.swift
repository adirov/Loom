import Foundation
import LoomGeometry
import LoomCore

extension LoomView {
    private static let tooltipDelay = 0.15

    public var tooltipRegions: [(rect: CGRect, text: String)] {
        zip(tooltipRects, tooltipTags).map { ($0, tooltipOwners[$1]?.description ?? "") }
    }

    func refreshTooltipDocument() {
        tooltipNodes = runtime.document.tooltipNodes
        if !tooltipTags.isEmpty { setTooltips([]) }
    }

    func deferTooltipSync() {
        tooltipSyncDue = ProcessInfo.processInfo.systemUptime + Self.tooltipDelay
        guard !tooltipSyncScheduled else { return }
        tooltipSyncScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.tooltipDelay) { [weak self] in self?.fireDeferredTooltipSync() }
    }

    private func fireDeferredTooltipSync() {
        let wait = tooltipSyncDue - ProcessInfo.processInfo.systemUptime
        if wait > 0.005 {
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in self?.fireDeferredTooltipSync() }
            return
        }
        tooltipSyncScheduled = false
        if hasTooltips { syncTooltips() }
    }

    func syncTooltips(includingProjection: Bool = false) {
        guard includingProjection || renderLayerHost == nil && !tooltipSyncScheduled else { return }
        let clip = projectedRect(fromView: bounds)
        var found = rustPage?.tooltipRegions(in: clip) ?? (runtime.realizedTooltipCount > 0 ? Self.tooltipRegions(under: runtime.root, clip: clip, nodes: tooltipNodes ?? []) : [])
        if renderLayerHost != nil {
            for i in found.indices { found[i].rect = viewRect(fromProjection: found[i].rect) }
        }
        setTooltips(found)
    }

    private func setTooltips(_ found: [LoomTooltipRegion]) {
        let prefix = LoomTooltipRegion.unchanged(found, since: tooltipRects)
        for i in 0..<prefix {
            if let owner = tooltipOwners[tooltipTags[i]], !owner.isEqual(to: found[i].text) { owner.setString(found[i].text) }
        }
        guard prefix != found.count || prefix != tooltipRects.count else { return }
        for tag in tooltipTags[prefix...] {
            removeToolTip(tag)
            tooltipOwners.removeValue(forKey: tag)
        }
        tooltipTags.removeSubrange(prefix...)
        tooltipRects.removeSubrange(prefix...)
        for region in found[prefix...] {
            tooltipRects.append(region.rect)
            let owner = NSMutableString(string: region.text)
            let tag = addToolTip(region.rect, owner: owner, userData: nil)
            tooltipTags.append(tag)
            tooltipOwners[tag] = owner
        }
    }
}

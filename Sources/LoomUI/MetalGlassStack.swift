import Foundation
import LoomCore
import QuartzCore

struct LoomMetalGlassStack {
    let lower: LoomMetalGlassGroup
    let upper: LoomMetalGlassGroup
    let fade: MetalGlassFade<CALayer>
    let buffer: LoomMetalGlassBuffer
    private let lowerPlan: LoomMetalGlassGroup.Plan
    private let upperPlan: LoomMetalGlassGroup.Plan

    @available(macOS 10.14, *)
    init?(_ groups: [LoomMetalGlassGroup], root: CALayer, scale: CGFloat, gamma: Double) {
        let lensed = groups.indices.filter { groups[$0].current.contains { $0.look.contentLensing } }
        guard lensed.count > 1, let pipelines = LoomMetalGlassPipelines.shared else { return nil }
        let under = lensed[lensed.count - 2], over = lensed[lensed.count - 1]
        let lower = groups[under], upper = groups[over]
        LoomLayerTransaction.flush()
        guard !lower.masksOutput, !upper.masksOutput, let beneath = lower.owner, let above = upper.owner,
              let fade = beneath.fade(beneath: above, in: root),
              fade.faded.allSatisfy({ $0.opacity == 1 || $0.allowsGroupOpacity }),
              fade.shared.allSatisfy({ !($0 is CAShapeLayer) && !($0 is CAGradientLayer) }),
              let lowerPlan = lower.plan(root: root, scale: scale, live: true, gamma: gamma), lowerPlan.lensed != nil,
              let upperPlan = upper.plan(root: root, scale: scale, live: true, gamma: gamma), upperPlan.lensed != nil,
              LoomMetalGlassStack.lenses(all: lower, beneath, plan: lowerPlan, in: root),
              lowerPlan.canvas.intersects(upperPlan.canvas),
              groups[(under + 1) ..< over].allSatisfy({ group in
                  group.owner.map { !LoomMetalGlassGroup.rootFrame($0, in: root, live: true).intersects(upperPlan.canvas) } ?? true
              }) else { return nil }
        self.lower = lower
        self.upper = upper
        self.fade = fade
        self.lowerPlan = lowerPlan
        self.upperPlan = upperPlan
        buffer = LoomMetalGlassBuffer(pipelines)
    }

    private static func lenses(all group: LoomMetalGlassGroup, _ owner: CALayer, plan: LoomMetalGlassGroup.Plan, in root: CALayer) -> Bool {
        guard let lensed = plan.lensed else { return false }
        var held = lensed.layer
        while held !== owner {
            guard held.opacity == 1, let holder = held.superlayer, !holder.paintsUnderGlass,
                  holder.sublayers?.allSatisfy({ $0 === held || $0 === group.output || $0.isHidden }) == true else { return false }
            held = holder
        }
        let area = lensed.rect.offsetBy(dx: plan.canvas.minX, dy: plan.canvas.minY).insetBy(dx: -1, dy: -1)
        let frame: (CALayer) -> CGRect = { LoomMetalGlassGroup.rootFrame($0, in: root, live: false) }
        return (!lensed.layer.paintsUnderGlass || area.contains(frame(lensed.layer))) && lensed.layer.paints(onlyWithin: area, apart: group.output, frame: frame)
    }

    func plan(_ group: LoomMetalGlassGroup) -> LoomMetalGlassGroup.Plan? {
        group === lower ? lowerPlan : group === upper ? upperPlan : nil
    }
}

final class LoomMetalGlassKeptBackdrop {
    let keeper = NSObject()
    let cropper = NSObject()
    var kept: (area: [Int], signature: Int, settled: Bool)?
}

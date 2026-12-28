import LoomCore

extension LoomBlur {
    static func install(_ l: LoomLayer, radius: CGFloat) {
        l.filters = (l.surface?.morphology?.filters ?? []) + [filter(radius)]
        l.hasFilters = true
    }

    static func setModel(_ l: LoomLayer, _ radius: CGFloat) {
        LoomLayerTransaction.begin(animated: false)
        if l.hasFilters {
            l.setValue(NSNumber(value: Double(radius)), forKeyPath: keyPath)
        } else {
            install(l, radius: radius)
        }
        LoomLayerTransaction.commit()
    }

    static func remove(_ l: LoomLayer) {
        l.removeAnimation(forKey: animationKey)
        guard l.hasFilters else { return }
        l.filters = l.surface?.morphology?.filters
        l.hasFilters = false
    }
}

import Foundation

package struct LoomRowMargins {
    package var list: CGFloat?
    package let grid: CGFloat?
    static let standard: CGFloat = 0.5

    package init(_ document: Document) {
        func margin(_ name: String) -> CGFloat? {
            guard let margin = document.meta[name]?.asDouble, margin.isFinite, margin >= 0 else { return nil }
            return CGFloat(margin)
        }
        list = margin("lazyMargin")
        grid = margin("lazyGridMargin")
    }
}

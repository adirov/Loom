import Foundation

package struct LoomRowMargins {
    package var list: CGFloat?
    package let grid: CGFloat?
    static let standard: CGFloat = 0.5
    static let edge: CGFloat = 64
    static let step: CGFloat = 0.25

    package init(_ document: Document) {
        func margin(_ name: String) -> CGFloat? {
            guard let margin = document.meta[name]?.asDouble, margin.isFinite, margin >= 0 else { return nil }
            return CGFloat(margin)
        }
        list = margin("lazyMargin")
        grid = margin("lazyGridMargin")
    }

    func ahead(of rows: Element, atLeast padding: CGFloat) -> CGFloat {
        let asked = rows.isLazyGrid ? grid ?? list : list
        return asked.map { max(padding, $0) } ?? Self.standard
    }
}

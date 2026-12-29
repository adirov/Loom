import Foundation

enum P2Atlas {
    static func unitRect(_ r: (x: Int, y: Int, width: Int, height: Int), width: Int, height: Int) -> CGRect? {
        guard contains(r, width: width, height: height) else { return nil }
        let w = CGFloat(width), h = CGFloat(height)
        return CGRect(x: CGFloat(r.x) / w, y: CGFloat(r.y) / h, width: CGFloat(r.width) / w, height: CGFloat(r.height) / h)
    }

    static func contains(_ r: (x: Int, y: Int, width: Int, height: Int), width: Int, height: Int) -> Bool {
        r.x >= 0 && r.y >= 0 && r.width > 0 && r.height > 0 && r.width <= width && r.height <= height && r.x <= width - r.width && r.y <= height - r.height
    }
}

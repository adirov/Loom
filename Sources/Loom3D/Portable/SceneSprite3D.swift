import Foundation

public final class SceneSprite3D {
    let rasterAsset = RasterAsset3D()
    struct Level {
        let width, height: Int
        let texels: [SIMD4<UInt8>]

        func reduced() -> Level {
            let w = max(1, width / 2), h = max(1, height / 2)
            var made: [SIMD4<UInt8>] = []
            made.reserveCapacity(w * h)
            for y in 0..<h {
                let rows = (y * height / h)..<((y + 1) * height / h)
                for x in 0..<w {
                    let columns = (x * width / w)..<((x + 1) * width / w)
                    let count = Int32(rows.count * columns.count)
                    var sum = SIMD4<Int32>(repeating: count / 2)
                    for row in rows {
                        for column in columns { sum &+= SIMD4(truncatingIfNeeded: texels[row * width + column]) }
                    }
                    made.append(SIMD4(truncatingIfNeeded: sum / count))
                }
            }
            return Level(width: w, height: h, texels: made)
        }

    }

    let levels: [Level]

    public static func accepts(width: Int, height: Int) -> Bool {
        (1...2048).contains(width) && (1...2048).contains(height) && width * height <= 1_048_576
    }

    public init?(width: Int, height: Int, bgra: [UInt8]) {
        guard Self.accepts(width: width, height: height), bgra.count == width * height * 4 else { return nil }
        var image = Level(width: width, height: height, texels: (0..<width * height).map {
            SIMD4(bgra[$0 * 4 + 2], bgra[$0 * 4 + 1], bgra[$0 * 4], bgra[$0 * 4 + 3])
        })
        var levels = [image]
        while image.width > 1 || image.height > 1 {
            image = image.reduced()
            levels.append(image)
        }
        self.levels = levels
    }
}

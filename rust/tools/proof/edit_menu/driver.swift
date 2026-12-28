import Foundation

enum LoomMenuPlacement {
    static func fit(_ at: CGFloat, length: CGFloat, limit: CGFloat, margin: CGFloat = 0) -> CGFloat {
        max(margin, at + length <= limit - margin ? at : at - length >= margin ? at - length : limit - length - margin)
    }
}

struct LoomMenuKeyboard {
    init(submenus _: Bool) {}
}

struct Typesetter {
    struct Palette { func face(_: Face) -> Face { Face() } }
    struct Face {}
    struct Line { let size: CGSize }
    enum Paint { case clear }

    let palette = Palette()
    var widths: [String: Double] = [:]

    func line(_ title: String, _: Face, _: Paint) -> Line { Line(size: CGSize(width: widths[title] ?? 0, height: 0)) }
}

final class Screen {
    var type = Typesetter(), size = CGSize.zero, rightToLeft = false
    var top: Screen { self }
    func localized(_ key: String) -> String? { key == "uRl-iY-unG.title" ? "Ausschneiden" : key }
}

var state: UInt64 = 4622
func next(_ limit: Int) -> Int {
    state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
    return Int((state >> 33) % UInt64(limit))
}

for index in 0..<240 {
    let screen = Screen()
    screen.size = CGSize(width: Double(80 + next(2_400)) / 4, height: Double(120 + next(3_200)) / 4)
    screen.rightToLeft = next(2) == 0
    let p = CGPoint(x: Double(next(Int(screen.size.width * 8))) / 8, y: Double(next(Int(screen.size.height * 8))) / 8)
    let guesses = index % 3 == 0 ? nil : next(9)
    let commands = (guesses.map { count in EditMenu.Misspelling(range: 0..<1, word: "w", guesses: (0..<count).map { "guess \($0)" }).commands } ?? []) + EditMenu.Command.editing
    let titles = commands.map { $0.title(screen.localized) }
    for title in titles { screen.type.widths[title] = Double(next(index % 5 == 0 ? 3_000 : 1_200)) / 7 }
    let enabled = Set(commands.filter { $0 != .noGuesses && next(4) > 0 })
    let menu = EditMenu(at: p, commands: commands, enabled: enabled, on: screen)
    let probes = (0..<6).map { _ in CGPoint(x: menu.frame.minX + Double(next(Int(menu.frame.width) + 9)) - 4, y: menu.frame.minY + Double(next(Int(menu.frame.height) * 2 + 9)) / 2 - 4) }
    func numbers(_ values: [CGFloat]) -> String { values.map { "\(Double($0))" }.joined(separator: " ") }
    func box(_ frame: CGRect) -> String { numbers([frame.origin.x, frame.origin.y, frame.size.width, frame.size.height]) }
    let widths = titles.map { title in "\(screen.type.widths[title]!)" }
    let works = commands.map { command in enabled.contains(command) ? "1" : "0" }
    let rows = menu.rows.map { row in row.title + ":" + box(row.frame) }
    let hits = probes.map { probe -> String in
        let command = menu.command(at: probe), row = menu.rows.firstIndex { $0.command == command }
        return numbers([probe.x, probe.y]) + " " + (row.map { "\($0)" } ?? "-")
    }
    var parts = [numbers([screen.size.width, screen.size.height, p.x, p.y])]
    parts.append(screen.rightToLeft ? "rtl" : "ltr")
    parts.append(guesses.map { "\($0)" } ?? "-")
    parts.append(widths.joined(separator: " "))
    parts.append(works.joined())
    parts.append(box(menu.frame))
    parts.append(numbers([menu.anchor.x, menu.anchor.y]))
    parts.append(menu.isReady ? "ready" : "empty")
    parts.append(rows.joined(separator: ","))
    parts.append(hits.joined(separator: ","))
    print(parts.joined(separator: "|"))
}
for height in stride(from: 100.0, through: 900.0, by: 7.5) {
    print("room|\(height)|\(min(8, max(1, Int((height - EditMenu.spellingHeight) / EditMenu.row))))")
}

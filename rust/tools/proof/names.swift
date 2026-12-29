import Foundation

let british = Locale(identifier: "en_GB"), american = Locale(identifier: "en_US")
let capitals = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".map(String.init), small = capitals.map { $0.lowercased() }
let pairs = capitals.flatMap { a in capitals.map { a + $0 } }
let triples = pairs.flatMap { a in capitals.map { a + $0 } }
let scripts = capitals.flatMap { a in small.flatMap { b in small.flatMap { c in small.map { a + b + c + $0 } } } }

func write(_ kind: String, _ codes: [String], _ name: (Locale, String) -> String?) {
    for code in codes {
        guard let world = name(british, code), !world.isEmpty else { continue }
        let own = name(american, code) ?? ""
        print(([kind, code, world] + (own == world ? [] : [own])).joined(separator: "\t"))
    }
}

write("language", (pairs + triples).map { $0.lowercased() } + ["root"]) { $0.localizedString(forLanguageCode: $1) }
write("region", pairs + triples + (0..<1000).map { String(format: "%03d", $0) }) { $0.localizedString(forRegionCode: $1) }
write("script", scripts) { $0.localizedString(forScriptCode: $1) }
write("currency", triples) { $0.localizedString(forCurrencyCode: $1) }

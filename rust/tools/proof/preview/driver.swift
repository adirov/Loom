import Foundation
import LoomCore
@_spi(LoomTools) import LoomUI

func unhex(_ text: Substring) -> String {
    if text == "-" { return "" }
    var bytes = [UInt8]()
    var index = text.startIndex
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        bytes.append(UInt8(text[index..<next], radix: 16)!)
        index = next
    }
    return String(decoding: bytes, as: UTF8.self)
}

func hex(_ text: String) -> String { text.isEmpty ? "-" : text.utf8.map { String(format: "%02x", $0) }.joined() }
func double(_ bits: Substring) -> Double { Double(bitPattern: UInt64(bits, radix: 16)!) }
func optionalDouble(_ bits: Substring) -> Double? { bits == "-" ? nil : double(bits) }
func describe(_ value: Double) -> String { "\(value)" }

func json(_ text: String) -> Any? { try? JSONSerialization.jsonObject(with: Data(text.utf8)) }

func canonical(_ value: Any?) -> String {
    switch value {
    case nil, is NSNull: return "null"
    case let flag as Bool where type(of: value!) == Bool.self: return flag ? "true" : "false"
    case let number as NSNumber:
        if String(cString: number.objCType) == "c" { return number.boolValue ? "true" : "false" }
        return describe(number.doubleValue)
    case let text as String: return "s" + hex(text)
    case let list as [Any]: return "[" + list.map { canonical($0) }.joined(separator: ",") + "]"
    case let record as [String: Any]: return "{" + record.keys.sorted().map { "k" + hex($0) + ":" + canonical(record[$0]) }.joined(separator: ",") + "}"
    case let number as Int: return describe(Double(number))
    case let number as Double: return describe(number)
    case let number as CGFloat: return describe(Double(number))
    default: return "?\(type(of: value!))"
    }
}

func rect(_ r: CGRect) -> String { [r.minX, r.minY, r.width, r.height].map { describe(Double($0)) }.joined(separator: ",") }

func errorText(_ error: Error) -> String { "ERR " + hex("\(error)") }

// Values: tokens joined by ".": N, B0, B1, I5, D<bits>, S<hex>, L<count> items, R<count> (key hex, value) pairs.
func value(_ tokens: inout ArraySlice<Substring>) -> Value {
    let token = tokens.removeFirst()
    let body = token.dropFirst()
    switch token.first! {
    case "N": return .null
    case "B": return .bool(body == "1")
    case "I": return .int(Int(body)!)
    case "D": return .double(double(body))
    case "S": return .string(unhex(body))
    case "L": return .list((0..<Int(body)!).map { _ in value(&tokens) })
    default:
        var record = [String: Value]()
        for _ in 0..<Int(body)! { let key = unhex(tokens.removeFirst()); record[key] = value(&tokens) }
        return .record(record)
    }
}

func cleanDump(_ events: [LoomPreviewEvent]) -> String {
    events.map { "\(describe($0.time.timeIntervalSince1970)),\(hex($0.name)),\(hex($0.arguments))" }.joined(separator: ";")
}

struct Compile { let source: String; let id: Int }
struct Failure: Error, LoomPreviewCompilationFailure { let message: String; let line: Int; let column: Int }

setvbuf(stdout, nil, _IOLBF, 0)
let presets = LoomPreviewDevicePreset.allCases

func transition(_ t: LoomPreviewSessionTransition) -> String {
    switch t {
    case .show: return "show"
    case let .blocked(title, detail): return "blocked:\(hex(title)):\(hex(detail))"
    case let .error(message): return "error:\(hex(message))"
    case .recompile: return "recompile"
    }
}

func sessionState(_ s: LoomPreviewSessionState<Compile>) -> String {
    let blocked = s.blocked.map { "\(hex($0.title)):\(hex($0.detail))" } ?? "nil"
    return "c=\(s.compilation.map { "\($0.id)" } ?? "nil") bc=\(s.blockedCompilation.map { "\($0.id)" } ?? "nil") b=\(blocked) e=\(s.error.map(hex) ?? "nil") p=\(s.pendingRecheck.map { "\($0.id)" } ?? "nil") s=\(hex(s.source(fallback: "fb")))"
}

while let line = readLine() {
    let parts = line.split(separator: " ", omittingEmptySubsequences: false)
    switch parts[0] {
    case "DD":
        let number = double(parts[1])
        print(hex(describe(number)) + " " + hex(Value.double(number).literal))
    case "V":
        let variants = json(unhex(parts[1])) as? [[String: Any]] ?? []
        let scenarios = parts[2] == "-" ? nil : try? LoomScenarioFile(json: json(unhex(parts[2])) as! [String: Any])
        let skins = parts[3] == "-" ? [] : unhex(parts[3]).split(separator: ",").map(String.init)
        do {
            let result = try LoomPreviewSheet.candidates(variants, source: "base", scenarios: scenarios, skins: skins) { edits, source in
                source + edits.compactMap { $0["new"] as? String }.joined()
            }
            print("OK " + result.map { "\(hex($0.label)),\(hex($0.skin)),\($0.scenario.theme ?? "nil"),\($0.scenario.width.map(describe) ?? "nil"),\($0.scenario.height.map(describe) ?? "nil"),\(describe($0.scale)),\(hex($0.source))" }.joined(separator: ";"))
        } catch { print(errorText(error)) }
    case "DV":
        do { print("OK \(try LoomPreviewSheet.decodeVariants(unhex(parts[1])).count)") } catch { print(errorText(error)) }
    case "TL":
        let candidate = LoomPreviewSheet.Candidate(source: "", skin: "", scenario: LoomScenario(), label: unhex(parts[1]), scale: CGFloat(double(parts[2])))
        print(hex(LoomPreviewSheet.tileLabel(for: candidate, size: CGSize(width: double(parts[3]), height: double(parts[4])))))
    case "RP":
        let tiles = parts[1...].filter { $0 != "-" }.map { tile -> (label: String, rows: [[String: Any]]) in
            let pair = tile.split(separator: ":", omittingEmptySubsequences: false)
            return (unhex(pair[0]), json(unhex(pair[1])) as? [[String: Any]] ?? [])
        }
        print(canonical(LoomPreviewSheet.variantReports(for: tiles)))
    case "AS":
        let variants = json(unhex(parts[1])) as? [[String: Any]] ?? []
        let sizes = parts[2].split(separator: ",").map { $0.split(separator: "x").map { Int($0)! } }
        let output = parts[4] == "-" ? nil : URL(fileURLWithPath: unhex(parts[4]))
        do {
            let all = try LoomPreviewSheet.candidates(variants, source: "base", scenarios: nil, skins: ["zinc", "amber"]) { _, source in source }
            var earlier = [[PreviewSheetLayout.Pixels]]()
            let reply = try LoomPreviewSheet.assemble(all, output: output, capture: { index, candidate, before in
                earlier.append(before)
                let size = sizes[index % sizes.count]
                let rows: [[String: Any]] = [["id": "title", "kind": "text", "text": candidate.label, "frame": [0, 0, size[0], size[1]]]]
                return LoomPreviewSheet.CapturedTile(image: index, pixels: PreviewSheetLayout.Pixels(width: size[0], height: size[1]), label: candidate.label, rows: rows)
            }, compose: { tiles, layout in
                parts[3] == "nil" ? nil : parts[3] == "empty" ? Data() : Data(unhex(parts[3]).utf8) + Data(tiles.map { UInt8($0.image) })
            })
            let written = output.map { " " + hex(String(decoding: (try? Data(contentsOf: $0)) ?? Data(), as: UTF8.self)) } ?? ""
            print("OK " + canonical(reply) + " " + earlier.map { $0.map { "\($0.width)x\($0.height)" }.joined(separator: "+") }.joined(separator: "/") + written)
        } catch { print(errorText(error)) }
    case "SL":
        let tiles = parts[1].split(separator: ",").map { pair -> PreviewSheetLayout.Pixels in
            let size = pair.split(separator: "x").map { Int($0)! }
            return PreviewSheetLayout.Pixels(width: size[0], height: size[1])
        }
        guard let layout = PreviewSheetLayout(tiles) else { print("nil"); continue }
        var frames = [CGRect]()
        var out = ["\(layout.width)x\(layout.height)"]
        for index in tiles.indices {
            let four = [layout.label(index), layout.picture(index), layout.topDownLabel(index), layout.topDownPicture(index)]
            frames += four
            out.append(four.map(rect).joined(separator: "|"))
        }
        let bounds = CGRect(x: 0, y: 0, width: layout.width, height: layout.height)
        out.append(frames.map { bounds.contains($0) ? "1" : "0" }.joined())
        out.append(frames.enumerated().flatMap { i, a in frames[..<i].map { a.intersects($0) ? "1" : "0" } }.joined())
        print(out.joined(separator: " "))
    case "SF":
        let tiles = parts[4] == "-" ? [] : parts[4].split(separator: ",").map { pair -> PreviewSheetLayout.Pixels in
            let size = pair.split(separator: "x").map { Int($0)! }
            return PreviewSheetLayout.Pixels(width: size[0], height: size[1])
        }
        print(PreviewSheetLayout.fits(CGSize(width: double(parts[1]), height: double(parts[2])), scale: CGFloat(double(parts[3])), after: tiles))
    case "ST":
        let layout = PreviewStageLayout(bounds: CGSize(width: double(parts[1]), height: double(parts[2])), preset: presets[Int(parts[3])!], previewWidth: optionalDouble(parts[4]).map { CGFloat($0) }, zoom: CGFloat(double(parts[5])))
        print([layout.stage, layout.header, layout.body, layout.bodyBounds, layout.preview].map(rect).joined(separator: "|") + " \(describe(Double(layout.corner))) \(describe(Double(layout.bodyCorner)))")
    case "SZ":
        print(describe(Double(PreviewStageLayout.zoom(CGFloat(double(parts[1]))))))
    case "SP":
        print(PreviewStageLayout.preset(forWidth: optionalDouble(parts[1]).map { CGFloat($0) }, current: presets[Int(parts[2])!]).map { "\(presets.firstIndex(of: $0)!)" } ?? "nil")
    case "SI":
        let target = CGRect(x: double(parts[3]), y: double(parts[4]), width: double(parts[5]), height: double(parts[6]))
        print(rect(PreviewStageLayout.inspectorLabel(size: CGSize(width: double(parts[1]), height: double(parts[2])), target: target, in: CGSize(width: double(parts[7]), height: double(parts[8])))))
    case "SQ":
        print(rect(PreviewStageLayout.performanceLabel(width: CGFloat(double(parts[1])), in: CGSize(width: double(parts[2]), height: double(parts[3])))))
    case "EV":
        let log = LoomPreviewEventLog()
        var out = [String]()
        for op in parts[1].split(separator: "/") {
            let fields = op.split(separator: ",", omittingEmptySubsequences: false)
            switch fields[0] {
            case "m": log.maxEvents = Int(fields[1])!
            case "c": log.clear()
            default:
                var tokens = fields[4].split(separator: ".")[...]
                var arguments = [Value]()
                for _ in 0..<Int(tokens.removeFirst().dropFirst())! { arguments.append(value(&tokens)) }
                let redact: ((Value) -> Value?)? = fields[2] == "1" ? { $0 == .string("secret") ? .string("<redacted>") : nil } : nil
                log.append(name: unhex(fields[3]), arguments: arguments, redact: redact, time: Date(timeIntervalSince1970: double(fields[1])))
            }
            out.append("\(log.maxEvents):" + cleanDump(log.events))
        }
        print(out.joined(separator: " | "))
    case "SS":
        var state = LoomPreviewSessionState<Compile>(source: { $0.source })
        var out = [String]()
        for op in parts[1].split(separator: "/") {
            let f = op.split(separator: ",", omittingEmptySubsequences: false)
            var note = ""
            switch f[0] {
            case "E":
                let consent: LoomEditorConsentState = f[5] == "A" ? .allowed : .blocked(title: unhex(f[6]), detail: unhex(f[7]))
                note = transition(state.evaluate(Compile(source: unhex(f[1]), id: Int(f[2])!), validatesBeforePreview: f[3] == "1", preValidationError: f[4] == "~" ? nil : unhex(f[4]), consent: consent))
            case "A": state.activate(Compile(source: unhex(f[1]), id: Int(f[2])!))
            case "R": note = transition(state.reviewConsent(Compile(source: unhex(f[1]), id: Int(f[2])!)))
            case "F": state.fail(Failure(message: unhex(f[1]), line: Int(f[2])!, column: Int(f[3])!))
            case "S": state.stopPreview()
            default: state.release()
            }
            out.append(note + " " + sessionState(state))
        }
        print(out.joined(separator: " | "))
    case "SY":
        print(LoomPreviewSymbol.parse(unhex(parts[1])).map { "\(hex($0.name)),\(describe($0.size)),\(hex($0.color))" } ?? "nil")
    default:
        print("unknown")
    }
}

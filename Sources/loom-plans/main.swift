import Foundation
import CLoomBridge
import LoomBridge

let output = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
for path in CommandLine.arguments.dropFirst(2) {
    let input = URL(fileURLWithPath: path)
    let name = input.deletingPathExtension().lastPathComponent
    let source = try String(contentsOf: input, encoding: .utf8)
    let plan = Array((name + source).utf8)
    let data = try Data(loom_page_compile_plan(UInt64(name.utf8.count), plan, plan.count).bytes())
    try data.write(to: output.appendingPathComponent(name + ".loomb"), options: .atomic)
}

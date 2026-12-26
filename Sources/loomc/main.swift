#if os(Linux) || os(Windows)
#if canImport(Glibc)
import Glibc
#elseif canImport(Musl)
import Musl
#elseif canImport(ucrt)
import ucrt
#endif
import Foundation
import LoomCore
import LoomFuzz
import LoomLanguageServer
import LoomTools

let arguments = CommandLine.arguments
let folder = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)
let root = LoomPortableCommandLine.option("--repo", in: arguments).map { URL(fileURLWithPath: $0) } ?? LoomHostProfile.current.tooling.repositoryRoot(from: folder, levels: 8)
if let code = LoomFuzzCommand.run(arguments, repositoryRoot: root, corpusDirectory: LoomHostProfile.current.tooling.fuzzCorpusDirectory, screens: LoomPortableCheck.repositoryScreens) { exit(code) }
if arguments.dropFirst().first == "lsp" { exit(LoomLanguageServer.serve(Array(arguments.dropFirst(2)))) }
LoomPortableCommandLine.main()
#else
import LoomCommandLine

LoomCommandLine.main()
#endif

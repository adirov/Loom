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
import LoomLanguageServer
import LoomTools

let arguments = CommandLine.arguments
if arguments.count > 1, ["lsp", "fuzz", "fuzz-run", "fuzz-input"].contains(arguments[1]) { exit(LoomLanguageServer.run(Array(arguments.dropFirst()))) }
LoomPortableCommandLine.main()
#else
import LoomCommandLine

LoomCommandLine.main()
#endif

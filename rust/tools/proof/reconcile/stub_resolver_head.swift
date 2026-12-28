
public struct LoomScreenResolver {
    public static var lockedScreen: ((String) -> Bool)? {
        get { LoomSourceCatalog.lockedScreen }
        set { LoomSourceCatalog.lockedScreen = newValue }
    }
    public static var versioning: LoomOverrideVersioning?
    public static var sources: LoomSourceCatalog?
    public static func isValidScreenId(_ id: String) -> Bool { LoomScreenID.isValid(id) }

    public var directory: URL?
    public var signer: LoomOverrideSigner?
    public var requireSignatures = false
    public var overrideTrust: LoomTrust = .user
    public var grantsAppAccess = false
    var libraries = LoomLibraries()
    var effectivePrelude: String? { nil }
    public var documentTrust: LoomTrust { grantsAppAccess ? .app : overrideTrust }
    public var refusesSensitive: Bool { overrideTrust != .app }
    public var overrideLibraries: LoomLibraries { refusesSensitive ? libraries.refusingSensitive() : libraries }

    public init(directory: URL?, signer: LoomOverrideSigner? = nil, requireSignatures: Bool = false) {
        self.directory = directory
        self.signer = signer
        self.requireSignatures = requireSignatures
    }

    public func isModule(_ id: String) -> Bool {
        LoomScreenResolver.sources?.isModule(id) == true
    }

    public func moduleLock(_ id: String) -> String? {
        guard let catalog = LoomScreenResolver.sources, catalog.isModule(id) else { return nil }
        return catalog.lockReason(of: id)
    }

    public func validateModule(id: String, source: String) -> String? {
        if let problem = moduleLock(id) { return problem }
        return nil
    }

    private func compileOverrideSource(id: String, source: String, prelude: String?, libraries: LoomLibraries) throws -> Document {
        try stubCompile(source)
    }


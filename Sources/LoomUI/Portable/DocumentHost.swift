import Foundation
import LoomCore

public protocol LoomDocumentHost: AnyObject {
    var runtime: LoomRustSession { get }
    var bounds: CGRect { get }
    func updateNow()
}

public protocol LoomSecretFieldHost: LoomDocumentHost {
    func secretField(_ name: String) -> LoomSecretField
}

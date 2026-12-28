import Foundation

enum Format: Hashable {
    case standard(UInt32)
    case named(String)

    static let text = standard(13)
    static let files = standard(15)
    static let deviceBitmap = standard(2)
    static let bitmap = standard(8)
    static let bitmapV5 = standard(17)
    static let standardFormats: Set<Format> = [.text, .files, .deviceBitmap, .bitmap, .bitmapV5]

    static let url = named("UniformResourceLocatorW")
    static let png = named("PNG")
    static let telegramText = named("TelegramTextPboardType")
    static let concealed = named("ExcludeClipboardContentFromMonitorProcessing")
    private static let pictures: Set<Format> = [.png, named("JFIF"), named("image/jpeg"), named("image/tiff"), named("Portable Document Format")]

    var limit: Int {
        if self == .url { return 128 << 10 }
        if self == .bitmap || self == .bitmapV5 { return 128 << 20 }
        return Self.pictures.contains(self) ? 64 << 20 : 4 << 20
    }
}

protocol ClipboardOwner: AnyObject {
    var sequence: UInt32 { get }
    var formats: [Format] { get }
    func open(writing: Bool) -> Bool
    func close() -> Bool
    func empty() -> Bool
    func size(_ format: Format) -> Int
    func read(_ format: Format, size: Int, count: Int) -> [UInt8]?
    func publish(_ format: Format, bytes: [UInt8]) -> Bool
}

final class Clipboard {
    private static let patience = 0.1
    private let lock = NSLock()
    private let owner: ClipboardOwner
    private let cancelled: () -> Bool

    init(_ owner: ClipboardOwner, cancelled: @escaping () -> Bool = { Task.isCancelled }) {
        self.owner = owner
        self.cancelled = cancelled
    }

    var changeCount: Int { Int(owner.sequence) }
    var formats: [Format] {
        let all = owner.formats, before = all.firstIndex(of: .bitmapV5).map { all[..<$0] } ?? []
        return before.contains(.bitmap) && before.contains(.deviceBitmap) ? all.filter { $0 != .bitmapV5 } : all
    }

    private func access<T>(writing: Bool = false, _ body: () -> T?) -> T? {
        lock.lock()
        defer { lock.unlock() }
        let deadline = ProcessInfo.processInfo.systemUptime + Self.patience
        while !cancelled() {
            if owner.open(writing: writing) {
                let value = cancelled() ? nil : body()
                return owner.close() ? value : nil
            }
            guard ProcessInfo.processInfo.systemUptime < deadline else { return nil }
            Thread.sleep(forTimeInterval: 0.005)
        }
        return nil
    }

    func read(_ format: Format) -> [UInt8]? {
        access {
            let sequence = owner.sequence, count = format != .bitmapV5 || formats.contains(format) ? owner.size(format) : 0
            guard count > 0, count <= format.limit, !cancelled(),
                  format != .bitmapV5 || (bitmapV5Fits(size: count) && sequence == owner.sequence && !cancelled()),
                  let bytes = owner.read(format, size: count, count: count), bytes.count == count,
                  sequence == owner.sequence, !cancelled() else { return nil }
            return bytes
        }
    }

    private func bitmapV5Fits(size: Int) -> Bool {
        guard size >= 124, let header = owner.read(.bitmapV5, size: size, count: 12), header.count == 12 else { return false }
        func field(_ offset: Int) -> Int64 {
            let bits = (0..<4).reduce(UInt32(0)) { $0 | UInt32(header[offset + $1]) << ($1 * 8) }
            return Int64(Int32(bitPattern: bits))
        }
        let width = field(4), height = abs(field(8))
        return field(0) == 124 && width > 0 && height > 0 && width <= Int64(Format.bitmapV5.limit) / 4 / height
    }

    func publish(_ offers: [(format: Format, bytes: [UInt8])], expecting sequence: UInt32? = nil) -> Bool {
        access(writing: true) {
            guard sequence == nil || sequence == owner.sequence, offers.allSatisfy({ !$0.bytes.isEmpty && $0.bytes.count <= $0.format.limit }),
                  !cancelled(), owner.empty() else { return false }
            for offer in offers where cancelled() || !owner.publish(offer.format, bytes: offer.bytes) {
                _ = owner.empty()
                return false
            }
            return true
        } ?? false
    }
}

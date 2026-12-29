import CLoomHost
import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
@_spi(LoomDesktop) import LoomUI

final class PathShape {
    let content: VectorContent
    let node: VectorNode
    let box: CGRect

    init?(_ vector: LoomVector) {
        content = vector.content
        guard let node = content.nodes.first(where: { !$0.group && $0.verbCount > 0 }), let box = content.box(node) else { return nil }
        self.node = node
        self.box = box
    }
}

public struct HostPicture {
    let id: UInt32
    var next: Double?
    var scale = 1.0
    var isLent = false
    var leaving: (id: UInt32, scale: Double, arrival: Double)?

    public init(id: UInt32, next: Double? = nil, scale: Double = 1.0) {
        (self.id, self.next, self.scale) = (id, next, scale)
    }

    var size: CGSize { CGSize(width: Double(loom_image_width(id)) / scale, height: Double(loom_image_height(id)) / scale) }
}

public final class Images {
    public enum Art {
        case vector(LoomVector, Icon)
        case bitmap(UInt32, scale: Double)
    }

    final class Note {
        fileprivate(set) var isHeld = true
        fileprivate var isAwaited = false
        fileprivate var art: Art?
        fileprivate var frame: Int

        fileprivate init(_ art: Art? = nil, frame: Int) { (self.art, self.frame) = (art, frame) }
    }

    struct Plate {
        let shape: String
        let color: ColorRef
        let inset: Double
        let side: Double

        init?(_ text: String) {
            let parts = text.split(separator: ":").map(String.init)
            guard parts.count == 4, let color = ColorRef(string: parts[1]), let inset = Double(parts[2]), let side = Double(parts[3]), side > 0 else { return nil }
            (shape, self.color, self.inset, self.side) = (parts[0], color, inset, side)
        }
    }

    public struct Icon: Decodable {
        private enum Keys: CodingKey { case file, tint, plate, flip, mirror, zoom }

        let file: String
        let tint: ColorRef?
        let base: Plate?
        let flip: Bool?
        let mirror: Bool?
        let zoom: Double?

        func parts(_ size: CGSize, in picture: CGRect) -> (plate: (CGRect, Radii, ColorRef)?, picture: CGRect, turn: Affine?) {
            var picture = picture, plate: (CGRect, Radii, ColorRef)?
            if let base {
                let k = picture.width / CGFloat(base.side), rect = picture.insetBy(dx: k * CGFloat(base.inset), dy: k * CGFloat(base.inset))
                plate = (rect, Radii(base.shape == "circle" ? Double(rect.width) / 2 : base.shape == "round" ? Double(k) * 5 : 0), base.color)
                picture = CGRect(x: picture.midX - size.width * k / 2, y: picture.midY - size.height * k / 2, width: size.width * k, height: size.height * k)
            }
            guard flip == true || mirror == true else { return (plate, picture, nil) }
            let x = Double(picture.midX), y = Double(picture.midY)
            return (plate, picture, Affine.translation(-x, -y).then(.scale(mirror == true ? -1 : 1, flip == true ? -1 : 1)).then(.translation(x, y)))
        }

        init(file: String, tint: String? = nil) {
            (self.file, self.tint) = (file, tint.flatMap { ColorRef(string: $0) })
            (base, flip, mirror, zoom) = (nil, nil, nil, nil)
        }

        public init(from decoder: Decoder) throws {
            let fields = try decoder.container(keyedBy: Keys.self)
            file = try fields.decode(String.self, forKey: .file)
            tint = try fields.decodeIfPresent(String.self, forKey: .tint).flatMap { ColorRef(string: $0) }
            base = try fields.decodeIfPresent(String.self, forKey: .plate).flatMap(Plate.init)
            flip = try fields.decodeIfPresent(Bool.self, forKey: .flip)
            mirror = try fields.decodeIfPresent(Bool.self, forKey: .mirror)
            zoom = try fields.decodeIfPresent(Double.self, forKey: .zoom)
        }
    }

    private let folder, mediaFolder: URL?
    private let icons: [String: Icon]
    private let media: [String: String]
    private var arts: [String: Art?] = [:]
    private var notes: [String: Note] = [:], leaving: Set<String> = []
    private var frame = 0, isPainting = false
    var recorded: [Note]?
    private(set) var handles: [String: UInt32] = [:]
    private var paths: [String: PathShape?] = [:]
    var symbols: [SystemSymbol.Look: SystemSymbol?] = [:]
    private var registeredImages: [String: (revision: Int, image: LoomLottieImage)] = [:]
    private var registryObserver: NSObjectProtocol?
    typealias ThemePicture = (pixels: [UInt8], width: Int, scale: Double)

    enum NamedPicture {
        case vector(LoomVector)
        case bitmap(ThemePicture)
    }

    private(set) var generation = 0
    private var iconSet: LoomIconCatalog?
    @_spi(PixelProof) public var proofCatalogDark: Bool?
    private var themed: ((String) -> ThemePicture?)?
    private var themePictures: [String: (picture: OwnedDerivedImage, scale: Double)?] = [:]
    private var named: ((String) -> NamedPicture?)?
    private var namedArts: [String: (art: Art, picture: OwnedDerivedImage?)?] = [:]
    private let grays = GrayImages()
    let samples = SampledImages()
    let bitmapScale = 2.0
    public var probe: (UInt32) -> (state: UInt32, size: CGSize) = { (loom_image_state($0), CGSize(width: Double(loom_image_width($0)), height: Double(loom_image_height($0)))) }
    var close: (UInt32) -> Void = loom_image_close
    private var session = loom_image_session()

    public init(icons: URL?, media: URL?) throws {
        #if LOOM_PORTABLE && !os(Android)
        loom_host_page_font_source { name in
            guard let (size, weight) = Screen.rustResourceOwner?.theme.fonts[String(cString: name)] else { return LoomPageFont() }
            return LoomPageFont(size: Double(size), weight: Palette.weight(weight))
        }
        loom_host_page_family_source { weight, isHost in
            let spec = FontSpec(weight: LoomFontWeight(number: weight).name, design: isHost ? FontSpec.designCode(.string("app")) : 0)
            Screen.rustResourceOwner?.theme.face(spec).family.withCString(loom_host_page_family)
        }
        loom_host_page_text_emoji_source { host, generation in
            guard let view = Screen.rustResourceOwner?.hostingView, let text = view.hostText(id: String(cString: host)), text.generation == generation else { return }
            let items = text.layout.emojiRects.filter { !$0.id.isEmpty && !$0.id.contains("\n") }
            let places: [Double] = items.flatMap { [Double($0.rect.minX), Double($0.rect.minY), Double($0.rect.width), Double($0.rect.height), $0.spoiler ? 1 : 0] }
            let tint = text.layout.inlineMediaTint.flatMap(Ink.init).map(\.packed) ?? 0
            places.withUnsafeBufferPointer { places in
                loom_host_page_text_emoji(Double(text.layout.size.width), Double(text.layout.size.height), tint, items.map(\.id).joined(separator: "\n"),
                                          LoomPageEmojiPlaces(data: places.baseAddress ?? UnsafePointer<Double>(bitPattern: 8)!, length: places.count))
            }
        }
        registrationsChanged = loom_host_page_registered_image_changed
        loom_host_page_image_versions { name in
            let name = String(cString: name)
            guard let screen = Screen.rustResourceOwner, let source = screen.painter.mediaPlayers.source(name), let id = source.dataID,
                  screen.images.supplementalMedia == nil, screen.images.host == nil || screen.images.hostUsesDeclaredNames && !screen.images.hostHandles(name) else { return LoomRegisteredAsset() }
            let image = screen.images.registeredImages[id]?.image
            return LoomRegisteredAsset(version: UInt64(source.payload?.revision ?? 0) + 1, handle: image.flatMap { loom_image_lottie_exists($0) ? $0.id : nil } ?? 0)
        }
        loom_host_page_image_relation { old, new in
            Screen.rustResourceOwner?.images.sameContent(String(cString: old), String(cString: new)).map { $0 ? 2 : 1 } ?? 0
        }
        loom_host_page_inline_media { owner, tint, index, count, name, x, y, width, height, hidden in
            guard let screen = Screen.rustResourceOwner, let element = screen.emojiOwners[Int(truncatingIfNeeded: owner)] else { return }
            if index == 0 { screen.emojiItems.removeAll(keepingCapacity: true) }
            screen.emojiItems.append((CGRect(x: x, y: y, width: width, height: height), String(cString: name), hidden))
            guard index + 1 == count else { return }
            for (i, picture) in screen.painter.emoji(screen.emojiItems, of: element, at: .zero, tint: Ink(rgba: tint)).enumerated() {
                if let p = picture { loom_host_page_inline_reply(UInt32(i), p.id, p.frame.minX, p.frame.minY, p.frame.width, p.frame.height) }
            }
        }
        loom_host_page_media_source { Screen.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, media: true) }
        loom_host_page_image_source { Screen.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, media: false) }
        #endif
        let isSet = icons?.pathExtension.lowercased() == "lvt"
        iconSet = isSet ? try icons.map(LoomIconCatalog.init(file:)) : nil
        let folder = isSet ? nil : icons
        self.folder = folder
        let index = folder?.appendingPathComponent("icons.json")
        self.icons = try index.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
            .map { try JSONDecoder().decode([String: Icon].self, from: Data(contentsOf: $0)) } ?? [:]
        mediaFolder = media?.deletingLastPathComponent()
        self.media = try media.map { try JSONDecoder().decode([String: String].self, from: Data(contentsOf: $0)) } ?? [:]
        registryObserver = NotificationCenter.default.addObserver(forName: LoomMediaData.didChange, object: nil, queue: nil) { [weak self] notification in
            guard let self, let id = notification.userInfo?[LoomMediaData.changedIDKey] as? String else { return }
            self.closeRegisteredImage(id)
            self.registrationsChanged()
            loom_host_redraw()
        }
    }

    deinit {
        if let registryObserver { NotificationCenter.default.removeObserver(registryObserver) }
        for item in registeredImages.values { loom_image_close_lottie(item.image) }
        Set(themePictures.keys).union(namedArts.keys).forEach { asking($0, false) }
        if session == loom_image_session() {
            handles.values.forEach(close)
            for case let symbol? in symbols.values { loom_image_symbol_close(symbol.id) }
        }
    }

    private func closeRegisteredImage(_ id: String) {
        guard let item = registeredImages.removeValue(forKey: id) else { return }
        samples.discard(item.image.id)
        loom_image_close_lottie(item.image)
    }

    func registeredPicture(_ source: LoomMediaSource) -> (image: LoomLottieImage, revision: Int)? {
        guard source.kind == "lottie", let id = source.dataID, let payload = source.payload else { return nil }
        if let known = registeredImages[id], known.revision == payload.revision {
            if known.image.id == 0 { return nil }
            if loom_image_lottie_exists(known.image) { return known }
        }
        closeRegisteredImage(id)
        guard !payload.data.isEmpty, payload.data.count <= loom_image_lottie_limit() else { return nil }
        let image = loom_image_load_lottie(Array(payload.data), payload.data.count)
        registeredImages[id] = (payload.revision, image)
        return image.id == 0 ? nil : (image, payload.revision)
    }

    private func open(_ url: URL) -> UInt32 {
        if let known = handles[url.path] { return known }
        let id = loom_image_open(url.path)
        handles[url.path] = id
        return id
    }

    public func art(_ name: String) -> Art? { hostHandles(name) ? nil : themeArt(name) }

    func themeArt(_ name: String) -> Art? {
        if let known = arts[name] { return known }
        if leaving.contains(name), isWatched(name) { drop(name) }
        if let note = notes[name] { keep(note); return note.art }
        if name.hasPrefix(LoomFlightRecord.ghostPrefix) { return nil }
        let note = Note(frame: frame)
        notes[name] = note
        note.art = themePicture(name)
        let isWatched = isWatched(name)
        note.isAwaited = isWatched && note.art == nil
        if note.art == nil, !isWatched {
            note.art = packed(name).map { .vector($0, Icon(file: name)) } ?? load(name) ?? namedArt(name)
            if note.art == nil { Log.missing("image", name) }
        }
        if isWatched || leaving.contains(name) || notes[name] !== note { keep(note) }
        else { (notes[name], arts[name]) = (nil, .some(note.art)) }
        return note.art
    }

    public func holds(_ name: String) -> Bool {
        if hostHandles(name) { return true }
        if let known = arts[name] { return known != nil }
        if notes[name] != nil || isWatched(name) { return art(name) != nil }
        return lookup(name) != nil || themePicture(name) != nil || packed(name) != nil || icon(name) != nil || namedArt(name) != nil
    }

    func isMissing(_ name: String) -> Bool { arts[name].map { $0 == nil } == true || notes[name].map { $0.art == nil } == true }

    public func awaits(_ name: String) -> Bool { notes[name]?.isAwaited == true }

    func keep(_ note: Note) {
        note.frame = frame
        recorded?.append(note)
    }

    func beginFrame() {
        let current = loom_image_session()
        if session != current {
            session = current
            (handles, symbols, registeredImages) = ([:], [:], [:])
            wear(icons: iconSet, pictures: themed, named: named)
        }
        for name in leaving where !mayShow(name) || isWatched(name) { drop(name) }
        samples.beginFrame()
        frame &+= 1
        isPainting = true
    }

    func endFrame() { isPainting = false }

    func invalidate(_ names: Set<String>) -> Bool {
        let isShown = names.contains { mayShow($0) && isWatched($0) }
        forget(names)
        return isShown
    }

    func forget(_ names: Set<String>) {
        for name in names { mayShow(name) ? hold(name) : drop(name) }
        letGoUnlessDrawn()
    }

    func letGoUnlessDrawn() {
        guard !isDrawn() else { return }
        leaving.forEach(drop)
        samples.beginFrame()
    }

    private func mayShow(_ name: String) -> Bool { notes[name].map { isPainting || $0.frame == frame } ?? (arts[name] != nil) }

    private func hold(_ name: String) {
        leaving.insert(name)
        guard let art = arts.removeValue(forKey: name) else { return }
        notes[name] = Note(art, frame: frame)
        generation += 1
    }

    private func drop(_ name: String) {
        leaving.remove(name)
        notes.removeValue(forKey: name)?.isHeld = false
        let theme = themePictures.removeValue(forKey: name), art = namedArts.removeValue(forKey: name)
        if theme != nil || art != nil { asking(name, false) }
        if let id = theme??.picture.id { discard(id) }
        if let id = art??.picture?.id { discard(id) }
    }

    private func discard(_ id: UInt32) {
        samples.discard(id)
        if let gray = grays.discard(id) { samples.discard(gray) }
    }

    private func packed(_ name: String) -> LoomVector? { lookup(name) == nil ? iconSet?.vector(named: name) : nil }

    func takesInk(_ name: String) -> Bool {
        guard !hostHandles(name) else { return false }
        if iconSet != nil, themePicture(name) == nil, packed(name) != nil { return true }
        guard named != nil, !isWatched(name) else { return false }
        if let known = namedArts[name] { return known != nil && themePicture(name) == nil }
        return icon(name) == nil && themePicture(name) == nil && namedArt(name) != nil
    }

    private func namedArt(_ name: String) -> Art? {
        guard let named, lookup(name) == nil, !name.utf8.contains(UInt8(ascii: ":")), LoomRuntimeLimits.isPlainImageName(name) else { return nil }
        if let known = namedArts[name] { return known?.art }
        namedArts[name] = .some(nil)
        asking(name, true)
        guard !hasSystemSymbol(name), let source = named(name), namedArts[name] != nil else { return nil }
        switch source {
        case let .vector(vector): namedArts[name] = (.vector(vector, Icon(file: name)), nil)
        case let .bitmap(source):
            guard let picture = OwnedDerivedImage(source.pixels, width: UInt32(source.width)) else { return nil }
            namedArts[name] = (.bitmap(picture.id, scale: source.scale), picture)
        }
        return namedArts[name]??.art
    }

    func wear(icons: LoomIconCatalog?, pictures: ((String) -> ThemePicture?)?, named: ((String) -> NamedPicture?)? = nil) {
        Set(themePictures.keys).union(namedArts.keys).forEach(drop)
        grays.discardVectors()
        (iconSet, themed, self.named, arts, notes, leaving) = (icons, pictures, named, [:], [:], [])
        generation += 1
    }

    private func themePicture(_ name: String, sized: Bool = false) -> Art? {
        if proofCatalogDark != nil, name.hasPrefix("\u{1f}") != sized { return nil }
        guard !name.isEmpty, lookup(name) == nil, themed != nil || proofCatalogDark != nil else { return nil }
        if let made = themePictures[name] { return made.map { .bitmap($0.picture.id, scale: $0.scale) } }
        themePictures[name] = .some(nil)
        asking(name, true)
        let result: (OwnedDerivedImage, Double)?
        if let dark = proofCatalogDark, case let entry = loom_proof_catalog_picture(name, dark), entry.id != 0,
           let picture = OwnedDerivedImage(owning: LoomDerivedImage(id: entry.id, ticket: entry.ticket)) {
            result = (picture, Double(loom_image_width(entry.id)) / entry.width)
        } else {
            result = themed?(name).flatMap { source in OwnedDerivedImage(source.pixels, width: UInt32(source.width)).map { ($0, source.scale) } }
        }
        guard themePictures[name] != nil else { return nil }
        themePictures[name] = .some(result)
        return result.map { .bitmap($0.0.id, scale: $0.1) }
    }

    func gray(_ name: String) -> Art? {
        switch art(name) {
        case let .vector(vector, icon)?: return .vector(grays.vector(name, vector), icon)
        case let .bitmap(id, scale)?: return .bitmap(grays.picture(id) ?? id, scale: scale)
        case nil: return nil
        }
    }

    static func isSymbol(_ name: String) -> Bool { !name.isEmpty && name.utf8.allSatisfy { 97...122 ~= $0 || 48...57 ~= $0 || $0 == 46 } }

    public func prepare(_ names: [String]) {
        for name in names where arts[name] == nil {
            if let file = lookup(name) { _ = open(file) }
            else if let (file, _) = icon(name), !Self.isDrawing(file) { _ = open(file) }
        }
    }

    private static func isDrawing(_ file: URL) -> Bool { file.pathExtension.lowercased() == "svg" }

    private func icon(_ name: String) -> (file: URL, entry: Icon)? {
        guard let folder else { return nil }
        let entry = icons[name] ?? Self.named(name)
        let root = LoomScreenBuild.sourceFile(folder, followingLinks: false), file = LoomScreenBuild.sourceFile(folder.appendingPathComponent(entry.file), followingLinks: false)
        guard file.path.hasPrefix(root.path + "/"), FileManager.default.fileExists(atPath: file.path) else { return nil }
        return (file, entry)
    }

    private func load(_ name: String) -> Art? {
        if let file = lookup(name) { return .bitmap(open(file), scale: 1) }
        guard let (file, entry) = icon(name) else { return nil }
        guard Self.isDrawing(file) else { return .bitmap(open(file), scale: bitmapScale) }
        do {
            return .vector(try LoomSVG.compile(String(contentsOf: file, encoding: .utf8)).vector, entry)
        } catch {
            Log.warn("\(file.lastPathComponent): \(error)")
            return nil
        }
    }

    private static func named(_ name: String) -> Icon {
        let parts = name.split(separator: ":").map(String.init)
        if parts.count > 1, parts[0] == "theme" {
            return Icon(file: parts[1] + ".svg", tint: parts.count > 2 ? parts[2] + (parts.count > 3 ? "@" + parts[3] : "") : nil)
        }
        if parts.count > 3, parts[0] == "symbol" { return Icon(file: "symbol." + parts[1] + ".svg", tint: parts[3] == "gray" ? "secondary" : parts[3]) }
        return Icon(file: (name.hasPrefix("icon.") ? String(name.dropFirst(5)) : name) + ".svg")
    }

    private func lookup(_ name: String) -> URL? {
        guard let mediaFolder, !name.isEmpty else { return nil }
        let file = media[name] ?? media.filter { $0.key.hasSuffix("*") && name.hasPrefix($0.key.dropLast()) }.max { $0.key.count < $1.key.count }?.value
        return file.map { mediaFolder.appendingPathComponent($0) }
    }

    @_spi(PixelProof) public var unboundMedia: ((String) -> Void)?
    private var registrationsChanged: () -> Void = {}
    var hostUsesDeclaredNames = false
    @_spi(PixelProof) public var supplementalMedia: ((String, CGSize) -> HostPicture?)? { didSet { registrationsChanged() } }
    public var host: ((String, CGSize) -> HostPicture?)? { didSet { hostUsesDeclaredNames = false; registrationsChanged() } }
    private(set) var hostMode = "fill"
    var asksHost: (String) -> Bool = { _ in false }
    private var asked: (name: String, handles: Bool, frame: Int)?
    var sameContent: (_ one: String, _ other: String) -> Bool? = { _, _ in nil }
    var hostLoads: (_ name: String, _ size: CGSize, _ mode: String) -> Bool = { _, _, _ in false }
    var isWatched: (String) -> Bool = { _ in false }
    var isDrawn: () -> Bool = { true }
    var asking: (_ name: String, _ isAsking: Bool) -> Void = { _, _ in }
    var hostSize: ((String) -> CGSize?)?

    func hostHandles(_ name: String) -> Bool {
        if !isPainting || asked?.frame != frame || asked?.name != name { asked = (name, asksHost(name), frame) }
        return asked?.handles == true
    }

    static func hostMode(_ mode: String) -> String { mode.isEmpty ? "fill" : mode }

    func hosted(_ name: String, _ size: CGSize, mode: String) -> HostPicture? {
        hostMode = Images.hostMode(mode)
        defer { hostMode = "fill" }
        if let live = host?(name, size) ?? supplementalMedia?(name, size) { return live }
        func bits(_ n: CGFloat) -> String { String(Double(n).bitPattern, radix: 16) }
        guard proofCatalogDark != nil, !name.isEmpty, !name.hasPrefix("\u{1f}"),
              size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
              case let .bitmap(id, scale)? = themePicture("\u{1f}\(bits(size.width))x\(bits(size.height))\u{1f}\(name)", sized: true) else { return nil }
        return HostPicture(id: id, scale: scale)
    }

    func pageImage(_ name: String, mode: String, size: CGSize, scale: Double, current: Ink, painter: Painter, flights: Flights? = nil, media: Bool = false) -> LoomPageImage {
        func borrowed(_ picture: HostPicture, template: Bool = false, isHosted: Bool = false) -> LoomPageImage {
            let leaving = picture.leaving
            return loom_host_page_borrowed_picture(picture.id, picture.scale, template, isHosted, picture.isLent,
                                                   leaving?.id ?? 0, leaving?.scale ?? 1, leaving?.arrival ?? 0)
        }
        if let id = painter.artworks[name] { return loom_page_artwork(id, size.width, size.height) }
        if name == "\u{1f}wallpaper" { return painter.themeWallpaperPicture().map { borrowed(HostPicture(id: $0), template: false) } ?? LoomPageImage() }
        let mask = mode == "\u{1f}mask"
        if !mask, let picture = painter.swipes.picture(named: name).map({ HostPicture(id: $0) }) ?? flights?.picture(named: name) ?? hosted(name, size, mode: mode) { return borrowed(picture, template: false, isHosted: true) }
        if !mask, let source = painter.mediaPlayers.source(name) {
            if source.isData, source.kind == "lottie" {
                return loom_page_registered(registeredPicture(source).map { borrowed(HostPicture(id: $0.image.id), isHosted: true) } ?? loom_page_image_miss(source.payload == nil ? LoomPicturePending : LoomPictureFailed))
            }
            if let id = picture(name) ?? picture(source.identity) { return borrowed(HostPicture(id: id)) }
        }
        if media { return picture(name).map { borrowed(HostPicture(id: $0)) } ?? loom_page_image_miss(LoomPictureAbsent) }
        switch mask ? maskArt(name) : art(name) {
        case let .bitmap(id, scale)?: return probe(id).state == 0 ? loom_page_image_miss(LoomPicturePending) : borrowed(HostPicture(id: id, scale: scale), template: takesInk(name))
        case let .vector(vector, icon)?:
            guard let natural = self.size(name, mask: mask), natural.width > 0, natural.height > 0 else { return loom_page_image_miss(LoomPictureFailed) }
            let factor = min((size == .zero ? 1 : max(size.width / natural.width, size.height / natural.height)) * scale,
                             PictureFrame.side / max(natural.width, natural.height),
                             sqrt(PictureFrame.pixels / (natural.width * natural.height)))
            guard factor.isFinite, factor > 0 else { return loom_page_image_miss(LoomPictureFailed) }
            let width = max(1, Int((natural.width * factor).rounded())), height = max(1, Int((natural.height * factor).rounded()))
            let tint = icon.tint.map { painter.palette.ink($0, "text").packed }, hasPlate = icon.base != nil
            guard let pixels = vector.pixels(width: width, height: height, current: current, icon: icon, plate: icon.base.flatMap { painter.palette.ink($0.color) }, tint: tint) else { return loom_page_image_miss(LoomPictureFailed) }
            let made = loom_image_derived_made(pixels, pixels.count, UInt32(width))
            return loom_page_vector(made, natural.width, natural.height, takesInk(name), tint != nil || hasPlate, hasPlate ? 0 : tint ?? 0)
        case nil:
            var image = LoomPageImage()
            if mask || awaits(name) { return loom_page_image_miss(awaits(name) ? LoomPicturePending : LoomPictureAbsent) }
            switch painter.stand(name) {
            case .empty:
                guard hostHandles(name) else { return loom_page_image_miss(LoomPictureAbsent) }
                return loom_page_image_miss(hostLoads(name, size, mode) ? LoomPicturePending : LoomPictureFailed)
            case .track: image.fallback_tint = painter.placeholderTrack.packed
            case let .person(gradient, _): (image.fallback_tint, image.fallback_end) = (gradient.stops[0].ink.packed, gradient.stops[1].ink.packed)
            }
            (image.width, image.height, image.has_tint) = (size.width, size.height, true)
            return image
        }
    }

    func picture(_ name: String) -> UInt32? { lookup(name).map(open) }

    func bitmap(_ name: String) -> UInt32? {
        guard case let .bitmap(id, _)? = art(name) else { return nil }
        return id
    }

    func kind(_ name: String) -> LoomContentTransition.Picture { name.isEmpty ? .none : lookup(name) != nil || art(name) == nil ? .hosted : .plain }

    public var held: ((String) -> Bool)?

    func maskArt(_ name: String) -> Art? { picture(name).map { .bitmap($0, scale: 1) } ?? themeArt(name) }

    func size(_ name: String) -> CGSize? { size(name, mask: false) }
    private func size(_ name: String, mask: Bool) -> CGSize? {
        if !mask, held?(name) == true { return nil }
        if !mask, hostHandles(name) { return hostSize?(name) }
        switch mask ? maskArt(name) : art(name) {
        case let .vector(vector, icon)?:
            if let base = icon.base { return CGSize(width: base.side, height: base.side) }
            let zoom = CGFloat(icon.zoom ?? 1)
            return CGSize(width: vector.size.width * zoom, height: vector.size.height * zoom)
        case let .bitmap(id, scale)?:
            let bitmap = probe(id)
            guard bitmap.state == 1 else { return nil }
            return CGSize(width: bitmap.size.width / scale, height: bitmap.size.height / scale)
        case nil: return nil
        }
    }

    func loading(_ name: String) -> Bool { held?(name) == true || bitmap(name).map { probe($0).state == 0 } == true }

    static func compilePath(_ data: String) -> LoomVector? {
        let clean = data.filter { $0 != "\"" && $0 != "<" && $0 != "&" }
        return try? LoomSVG.compile("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\" viewBox=\"0 0 100 100\"><path d=\"\(clean)\"/></svg>").vector
    }

    func path(_ data: String) -> PathShape? {
        if let known = paths[data] { return known }
        let made = Self.compilePath(data).flatMap(PathShape.init)
        if paths.count > 512 { paths.removeAll() }
        paths[data] = .some(made)
        return made
    }
}

#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI

final class DocumentMenu {
    struct Place {
        var anchor: LoomMenuAnchorPlacement?
        var covered: CGRect?

        init(covering covered: CGRect? = nil) { self.covered = covered }

        init(_ options: [String: Value]) { anchor = LoomMenuAnchorPlacement.parse(options) }
    }

    struct Answers {
        var picked: (Value?) -> Void
        var hovered: ((Value) -> Void)?
        var slid: ((Value, String?, Double, Bool) -> Void)?
        var more: ((Value) -> Void)?
    }

    private final class Origin {
        let id: Value
        init(_ id: Value) { self.id = id }
    }

    private static let chrome = Result { try LoomCompiler.compile(source) }
    private static let source = #"""
    meta background = "clear"
    state items = []
    state selected = -1
    state hovered = -1
    state scrolls = false
    state least = 0
    state room = 400
    state live = nil

    func lit(i) = i == selected || i == hovered ? "text@0.1" : "clear"
    func tenths(v, suffix) = fixed(v, 1) + suffix
    func spoken(row, v) = row.slider.speed ? tenths(v, "x") : str(round(v * 100)) + "%"
    func level(row) = live != nil && live.id == row.id ? live.value : row.slider.value
    func on(row) = row.preset != nil && live != nil ? round(live.value * 10) == round(row.preset * 10) : row.checked
    func ink(row) = row.quiet ? "secondary" : row.red ? "red" : "text"
    func snapped(s, v) = v <= s.min + 0.08 ? s.min : v >= s.max - 0.08 ? s.max : v > s.mid - 0.08 && v < s.mid + 0.08 ? s.mid : v
    on slide(row, v, final) { live = ["id": row.id, "value": v]; emit("slid", row.id, row.slider.change, v, final) }
    on loadMore(id) { emit("menuLoadMore") }

    component Drawing(name, art, size) {
        if art { Image(name).frame(width: size, height: size).contentMode("fit").color(.text) } else { Media(name).frame(width: size, height: size).color(.text) }
    }
    component Row(row, i) {
        HStack(spacing: 0) {
            VStack(spacing: 0, alignment: .leading) {
                if row.spans != nil { Text(spans: row.spans).font(size: 13, weight: row.strong ? .medium : .regular).color(ink(row)).lineLimit(row.lines).frame(maxWidth: row.wrap > 0 ? min(row.wrap, room) : room) }
                else { Text(row.title).font(size: 13, weight: row.strong ? .medium : .regular).color(ink(row)).lineLimit(row.lines).frame(maxWidth: row.wrap > 0 ? min(row.wrap, room) : room) }
                if row.detail != "" { Text(row.detail).font(size: 13).color(.secondary).lineLimit(1).frame(maxWidth: room) }
            }
            Spacer()
            if row.badge != nil {
                Text(row.badge.text).font(size: 11, weight: .medium).color(row.badge.color).padding(h: 4).frame(minWidth: 16, height: 16).textAlign(.center).background(.accent).cornerRadius(8).margin(leading: 8, trailing: row.badge.gap)
            }
            if row.spinner != nil { Spinner().color(row.spinner.color).frame(width: row.spinner.width, height: row.spinner.height).margin(leading: 8, trailing: row.spinner.gap) }
            if row.key != "" { Text(row.key).font(size: 13).color(.secondary).lineLimit(1).margin(leading: 20) }
            if row.checked || row.preset != nil {
                Path("M0 4.5L3 8L9 0.5").border(.accent, width: 1.5).lineCap("round").frame(width: 9, height: 8.5).opacity(!on(row) ? 0 : row.enabled ? 1 : 0.4).margin(leading: 14)
            }
            if row.opens { Path("M0 0L4 4L0 8").border(.text, width: 1.5).lineCap("round").frame(width: 4, height: 8).opacity(row.enabled ? 0.6 : 0.3).flipsForRightToLeft().margin(leading: 19) }
        }.padding(h: 9, v: 4).frame(minHeight: 26).fillWidth().background(row.quiet ? "clear" : lit(i)).cornerRadius(7).margin(h: 5, v: 1)
    }
    component Entry(row, i) {
        if row.separator {
            Rect().fill(.separator).frame(height: 1).fillWidth().margin(h: 14, v: 4).accessibility(role: "none")
        } else if row.strip != nil {
            HStack(spacing: 2) {
                for tile, n in row.strip key n {
                    ZStack { Drawing(name: tile.name, art: tile.art, size: tile.size) }.frame(width: tile.size + 8, height: tile.size + 8).cornerRadius(7).hoverColor("text@0.1")
                        .onTap { emit("tile", tile.id) }.disabled(tile.id == nil).accessibility(tile.label, role: tile.id == nil ? "none" : "button")
                }
            }.margin(h: 6, v: 1).id("menu.\(i)")
        } else if row.slider != nil {
            HStack(spacing: 9) {
                if row.slider.name != nil {
                    let quiet = level(row) <= row.slider.min
                    Drawing(name: quiet ? row.slider.off : row.slider.name, art: quiet ? row.slider.offArt : row.slider.art, size: 18)
                }
                Slider(level(row), min: row.slider.min, max: row.slider.max, lineWidth: 3).disabled(!row.enabled).frame(minWidth: 130, height: 26).fillWidth().id("menu.slider.\(i)")
                    .onChange { let v = snapped(row.slider, newValue); if v != level(row) { emit("slide", row, v, false) } }
                    .onScrub { if phase == "end" { emit("slide", row, level(row), true) } }
                    .accessibility(row.title, role: "slider", value: spoken(row, level(row)))
                    .accessibilityAdjustable(increment: { emit("slide", row, min(row.slider.max, level(row) + (row.slider.max - row.slider.min) / 20), true) }, decrement: { emit("slide", row, max(row.slider.min, level(row) - (row.slider.max - row.slider.min) / 20), true) })
                if row.slider.speed { Text(tenths(level(row), "x")).font(size: 13, weight: .semibold, design: .rounded).monospaced().color(.text).textAlign(.trailing).frame(width: 34).accessibility(role: "none") }
            }.padding(h: 9).frame(height: 26).fillWidth().background(i == hovered ? "text@0.1" : "clear").cornerRadius(7).margin(h: 5, v: 1).id("menu.\(i)")
        } else if row.follow != nil {
            Text(live == nil ? row.title : tenths(live.value, row.follow)).font(size: 13, weight: .semibold, design: .rounded).monospaced().color(.text).lineLimit(1).textAlign(.center).frame(height: 24).padding(h: 24).fillWidth().id("menu.\(i)")
        } else if row.heading {
            Row(row: row, i: i).id("menu.\(i)")
        } else {
            Row(row: row, i: i).disabled(!row.enabled).pressOpacity(1).onTap { emit("menuPick", i) }.onMenu { if row.opens { emit("menuOpen", i) } }
                .accessibility(row.name, role: "menuItem", value: row.detail, help: row.key, selected: row.checked || row.preset != nil ? on(row) : nil).id("menu.\(i)")
        }
    }
    component Rows() { VStack(spacing: 0) { for row, i in items key i { Entry(row: row, i: i) } }.padding(v: 5).frame(minWidth: least).fillWidth() }

    if scrolls { ScrollView { Rows() }.loadMore(id: "menu", threshold: 200, token: count(items)).id("menu.list") } else { Rows() }
    """#

    let presenter: LoomMenuPresenter
    private(set) weak var opener: Screen?
    private let root = Origin(.null)
    private var origins: [[Value]: Origin] = [:]
    private var rows: [LoomMenuEntry] = []
    private var levels: [Weak] = []
    private var isSliding = false
    private var answers: Answers?
    var isShown: Bool { !presenter.isClosed }

    private struct Weak { weak var view: LoomView? }

    private init(_ values: [Value], from opener: Screen, in host: HostWindow, least: CGFloat, answers: Answers) throws {
        let chrome = try Self.chrome.get(), palette = opener.type.palette
        (self.opener, self.answers) = (opener, answers)
        var origins: [[Value]: Origin] = [:]
        rows = Self.read(values, on: opener, under: [], &origins)
        self.origins = origins
        let state: [String: Value] = ["room": .double(Double(max(60, (host.stage?.window.root.bounds.width ?? 0) - 150))), "least": .double(Double(least))]
        presenter = LoomMenuPresenter(entries: rows, style: Self.style(palette)) { items in
            do { return try .chrome(chrome, for: opener, state: state.merging(["items": items]) { $1 }) } catch { preconditionFailure("\(error)") }
        }
        (presenter.rootSource, presenter.blocksParentInput) = (root, true)
        presenter.onLevel = { [weak self] view, _ in self?.levels.append(Weak(view: view)) }
        presenter.shouldPick = { _, entry in entry.data.fields?["picks"]?.isTruthy != false }
        presenter.onPick = { [weak self] _ in self?.finish(self?.presenter.pickedRow?.entry.id) }
        presenter.onClose = { [weak self, weak host] in
            guard let self else { return }
            if host?.menu === self { host?.menu = nil }
            finish(nil)
        }
        presenter.onEvent = { [weak self] name, arguments in self?.hears(name, arguments) == true }
        if let hovered = answers.hovered { presenter.onHover = { hovered($1.id) } }
        if let more = answers.more { presenter.onLoadMore = { more(($0 as? Origin)?.id ?? .null) } }
    }

    private static func style(_ palette: Palette) -> LoomMenuPresenter.Style {
        LoomMenuPresenter.Style(backdrop: .veil, dark: palette.isDark, fill: .ink(palette.ink(ColorRef(string: "card"), "card").opaque(1)), consumeOutsideClick: true, keyboardSubmenus: true)
    }

    func followTheme() {
        guard let opener, opener.type.palette.isDark != presenter.style.dark else { return }
        presenter.wear(Self.style(opener.type.palette))
        for level in levels { level.view?.screen?.takeTheme(of: opener) }
    }

    private func hears(_ name: String, _ arguments: [Value]) -> Bool {
        switch name {
        case "tile":
            finish(arguments.first)
            return true
        case "slid":
            guard arguments.count == 4, let value = arguments[2].asDouble else { return false }
            isSliding = !arguments[3].isTruthy
            answers?.slid?(arguments[0], arguments[1].asString, value, arguments[3].isTruthy)
            return false
        default: return false
        }
    }

    private func finish(_ value: Value?) {
        let answers = answers
        self.answers = nil
        answers?.picked(value)
    }

    func close() { presenter.close() }

    func update(_ values: [Value]) {
        guard let opener else { return }
        rows = Self.read(values, on: opener, under: [], &origins)
        guard !rows.isEmpty else { return close() }
        if !isSliding { for level in levels { level.view?.runtime.set("live", .null) } }
        func refresh(_ entries: [LoomMenuEntry], from origin: Origin) {
            presenter.update(source: origin, entries: entries)
            for entry in entries { if let origin = entry.source as? Origin { refresh(entry.submenu, from: origin) } }
        }
        refresh(rows, from: root)
    }

    @discardableResult
    static func show(_ values: [Value], from screen: Screen, over pane: LoomHostView? = nil, at place: Place = Place(), _ answers: Answers) -> DocumentMenu? {
        let host = Desktop.window(of: screen)
        guard let stage = host.stage, let view = pane ?? stage.view(of: screen) else {
            Log.note("a menu needs a window")
            return nil
        }
        let menu: DocumentMenu
        do { menu = try DocumentMenu(values, from: screen, in: host, least: place.covered?.width ?? 0, answers: answers) } catch {
            Log.warn("\(error)")
            return nil
        }
        guard !menu.rows.isEmpty else { return nil }
        host.menu?.close()
        let event = stage.pointerEvent(at: menu.trigger(at: place, on: screen), like: (view as? LoomView)?.pressTapEvent)
        stage.screen.makeWay()
        host.menu = menu
        menu.presenter.show(event: event, from: view)
        loom_host_redraw()
        return menu
    }

    private func trigger(at place: Place, on screen: Screen) -> CGPoint {
        let button = screen.menuButton.map { (frame: $0, x: $0.width, y: $0.height) }
        let target = place.anchor.flatMap { place in screen.anchorRect(id: place.trailingAnchor).map { (frame: $0, x: CGFloat(place.anchorX), y: CGFloat(place.anchorY)) } }
        func measured() -> LoomView? { try? .chrome(Self.chrome.get(), for: screen, state: ["items": .list(rows.map(\.data)), "least": .double(Double(place.covered?.width ?? 0))]) }
        if let covered = place.covered {
            if covered.size == .zero { return covered.origin }
            presenter.staysAtTrigger = true
            let row = rows.firstIndex { $0.data.fields?["checked"]?.isTruthy == true } ?? 0, view = measured()
            if rows[row].selectable, rows[row].enabled { presenter.firstRow = row }
            _ = view.map { LoomMenuLayout.naturalSize($0) }
            let middle = view.flatMap { view in view.element(id: "menu.\(row)").map { view.rect(of: $0).midY } } ?? 0
            return CGPoint(x: screen.rightToLeft ? covered.maxX + 2 : covered.minX - 2, y: covered.midY - middle)
        }
        guard let (frame, x, y) = target ?? button else { return screen.placement.apply(screen.menuPoint) }
        presenter.staysAtTrigger = true
        let width = max(measured().map { LoomMenuLayout.naturalSize($0) }?.width ?? 0, LoomMenuLayout.minWidth) + 2
        return CGPoint(x: screen.rightToLeft ? frame.maxX - x + width : frame.minX + x - width, y: frame.minY + y)
    }

    private static func read(_ values: [Value], on screen: Screen, under path: [Value], _ origins: inout [[Value]: Origin]) -> [LoomMenuEntry] {
        var rows: [LoomMenuEntry] = []
        for (index, value) in values.enumerated() {
            if let row = entry(value, at: index, on: screen, under: path, &origins) { rows.append(row) }
        }
        return LoomMenuEntry.purify(rows)
    }

    private static func entry(_ value: Value, at index: Int, on screen: Screen, under path: [Value], _ origins: inout [[Value]: Origin]) -> LoomMenuEntry? {
        let fields = (value.fields ?? ["title": value]).filter { $0.value != .null }
        guard fields["media"] == nil else {
            Log.note("menu row with media is not drawn")
            return nil
        }
        func flag(_ name: String, _ missing: Bool = false) -> Bool { fields[name]?.isTruthy ?? missing }
        func text(_ name: String) -> String { fields[name]?.text ?? "" }
        let id = fields["id"] ?? .int(index), here = path + [id], submenu = read(fields["items"]?.asList ?? [], on: screen, under: here, &origins)
        let slider = fields["slider"].flatMap(LoomMenuSlider.parse).map { Self.slider($0, on: screen) }, strip = fields["strip"].map { LoomMenuTile.parseStrip($0).map { Self.tile($0, on: screen) } }
        guard !flag("omitEmpty") || !submenu.isEmpty, fields["strip"] == nil || strip?.isEmpty == false, fields["slider"] == nil || slider != nil else { return nil }
        let spans = fields["spans"].flatMap { LoomSpans.plainText($0).isEmpty ? nil : $0 }, name = fields["title"]?.text ?? spans.map(LoomSpans.plainText) ?? ""
        let heading = flag("header"), inert = heading || fields["follow"] != nil || slider != nil || strip != nil, enabled = flag("enabled", true), wrap = max(0, fields["wrap"]?.asFiniteDouble ?? 0)
        let shown = spans == nil && !flag("full") && wrap == 0 && !inert && name.count > 30 ? String(name.prefix(27)) + "..." : name, accessory = fields["accessory"]?.fields ?? [:]
        func number(_ name: String, _ missing: Double) -> Value { .double(accessory[name]?.asFiniteDouble.flatMap { $0 > 0 ? $0 : nil } ?? missing) }
        let badge = accessory["text"].map { ["text": Value.string($0.text), "color": accessory["color"] ?? .string("white"), "gap": number("gap", 0)] }.map { Value.record(LoomRecord($0)) }
        let spinner = accessory["spinner"]?.isTruthy == true ? Value.record(["color": accessory["color"] ?? .string("secondary"), "width": number("width", 16), "height": number("height", 16), "gap": number("gap", 0)]) : .null
        var data: [String: Value] = [
            "id": id, "title": .string(shown), "name": .string(name), "separator": .bool(flag("separator")), "heading": .bool(heading), "enabled": .bool(enabled), "quiet": .bool(heading || !enabled),
            "red": .bool(flag("destructive")), "checked": .bool(flag("checked")), "picks": .bool(flag("picks", true)), "opens": .bool(!submenu.isEmpty), "strong": .bool(text("detail").isEmpty && !text("subtitle").isEmpty),
            "detail": .string(text("detail").isEmpty ? text("subtitle") : text("detail")), "key": .string(LoomKeyNames.label(text("key"))), "wrap": .double(wrap), "lines": .int(wrap > 0 ? 0 : name.contains("\n") ? 2 : 1),
        ]
        (data["spans"], data["badge"], data["spinner"], data["slider"], data["strip"]) = (spans ?? .null, badge ?? .null, spinner, slider ?? .null, strip.map(Value.list) ?? .null)
        (data["follow"], data["preset"]) = (text("follow").isEmpty ? .null : fields["follow"], fields["sliderPreset"] ?? .null)
        var entry = LoomMenuEntry(title: name, enabled: enabled && !heading, separator: flag("separator"), key: text("key"), submenu: submenu, data: .record(LoomRecord(data)), hovers: flag("hover") && !inert && submenu.isEmpty)
        (entry.id, entry.inert, entry.picksWithSubmenu) = (id, inert, !submenu.isEmpty && fields["id"] != nil && flag("picks", true))
        if !submenu.isEmpty {
            origins[here] = origins[here] ?? Origin(id)
            entry.source = origins[here]
        }
        return entry
    }

    private static func drawing(_ name: String, on screen: Screen) -> (name: Value, art: Value) {
        let isArt = name.hasPrefix("icon.") || screen.images.holds(name) || screen.images.awaits(name)
        return (.string(isArt || name.hasPrefix("lottie:") ? name : "lottie:" + name), .bool(isArt))
    }

    private static func slider(_ slider: LoomMenuSlider, on screen: Screen) -> Value {
        let on = drawing(slider.icon, on: screen), off = drawing(slider.iconOff, on: screen)
        return .record(["min": .double(slider.min), "max": .double(slider.max), "value": .double(slider.value), "mid": .double(slider.middle), "speed": .bool(slider.isSpeed),
                        "name": slider.icon.isEmpty ? .null : on.name, "art": on.art, "off": off.name, "offArt": off.art, "change": slider.onChange.map(Value.string) ?? .null])
    }

    private static func tile(_ tile: LoomMenuTile, on screen: Screen) -> Value {
        let shown = tile.kind == .icon ? drawing(tile.source, on: screen) : (name: .string(tile.source), art: .bool(tile.kind == .image))
        let label = [tile.label, tile.id == .null ? "" : tile.id.text, tile.source].first { !$0.isEmpty } ?? ""
        return .record(["id": tile.id, "name": shown.name, "art": shown.art, "size": .double(tile.size), "label": .string(label)])
    }

    static func implement(in registry: LoomLibraries) {
        if registry.function("ui.menu", kind: .action) != nil {
            registry.implementAction("ui.menu") { arguments, call in
                guard let screen = call.renderer as? Screen, arguments.count > 1, let items = arguments[1].asList else { return }
                let options = arguments.count > 3 ? arguments[3].fields ?? [:] : [:]
                func event(_ value: Value?) -> String? { value.flatMap { $0.asString }.flatMap { $0.isEmpty ? nil : $0 } }
                let slide = event(options["slide"])
                let menu = show(items, from: screen, at: Place(options), Answers(picked: { value in
                    if let value { call.send(arguments[0].text, [value]) }
                    if let close = event(options["close"]) { call.send(close, []) }
                }, hovered: event(arguments.count > 2 ? arguments[2] : nil).map { name in { call.send(name, [$0]) } }, slid: { id, change, value, final in
                    if let slide { call.send(slide, [id, .double(value), .bool(final)]) } else if let change, !change.isEmpty { call.send(change, [.double(value), .bool(final)]) }
                }, more: event(options["more"]).map { name in { call.send(name, [$0]) } }))
                if menu != nil, let open = event(options["open"]) { call.send(open, []) }
            }
        }
        if registry.function("ui.menu", kind: .async) != nil {
            registry.implementAsync("ui.menu") { arguments, call in
                call.waiveTimeout()
                guard let screen = call.renderer as? Screen, let items = arguments.first?.asList else { return call.reply(.null) }
                let menu = show(items, from: screen, Answers(picked: { call.reply($0 ?? .null) }, slid: { _, change, value, final in
                    if let change, !change.isEmpty { call.send(change, [.double(value), .bool(final)]) }
                }))
                if menu == nil { call.reply(.null) }
            }
        }
        if registry.function("ui.menuUpdate", kind: .action) != nil {
            registry.implementAction("ui.menuUpdate") { arguments, call in
                guard let screen = call.renderer as? Screen, let items = arguments.first?.asList, let menu = Desktop.window(of: screen).menu, menu.isShown, menu.opener === screen else { return }
                menu.update(items)
                loom_host_redraw()
            }
        }
    }
}
#endif

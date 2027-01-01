import AppKit
import Combine
import SwiftUI
import StudioKit

struct BrowserGrid: NSViewRepresentable {
    let lib: Library
    let rowHeight: CGFloat
    let camelot, fill, colored: Bool
    let relation: (String) -> Int
    let edits: (Bool) -> Void

    func makeNSView(context: Context) -> BrowserPane { BrowserPane(lib) }

    func updateNSView(_ view: BrowserPane, context: Context) {
        view.rows.edits = edits
        view.head.order = (lib.sort, lib.reversed)
        view.rows.show(rowHeight: rowHeight, camelot: camelot, fill: fill, colored: colored, relation: relation)
    }

    static func dismantleNSView(_ view: BrowserPane, coordinator: ()) { view.rows.settle() }
}

final class BrowserPane: NSView {
    let rows: BrowserRows
    let head: BrowserHeader
    private let scroll: BrowserScroll
    private let rule = NSView(), marker = NSView()

    init(_ lib: Library) {
        let shape = BrowserArrangement(lib.previews ? nil : UserDefaults.standard.data(forKey: BrowserArrangement.key))
        rows = BrowserRows(lib, shape)
        head = BrowserHeader(lib, rows)
        scroll = BrowserScroll(rows)
        super.init(frame: .zero)
        registerForDraggedTypes([.string])
        wantsLayer = true
        for view in [scroll, head, rule, marker] { addSubview(view) }
        rule.wantsLayer = true
        rule.layer?.backgroundColor = BrowserInk.gray(0.15)
        marker.wantsLayer = true
        marker.layer?.backgroundColor = BrowserInk.ink
        marker.isHidden = true
        rows.arranged = { [head] in head.spans = $0 }
        head.mark = { [weak self] in self?.mark($0) }
        head.shaped = { [rows] shape, done in
            rows.shape = shape
            if done, !lib.previews { UserDefaults.standard.set(shape.data, forKey: BrowserArrangement.key) }
        }
        NotificationCenter.default.addObserver(self, selector: #selector(rearranged), name: TakeOver.arranged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
    }

    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        let top = BrowserHeader.height
        head.frame = NSRect(x: 0, y: 0, width: bounds.width, height: top)
        rule.frame = NSRect(x: 0, y: top, width: bounds.width, height: 1)
        scroll.frame = NSRect(x: 0, y: top + 1, width: bounds.width, height: max(0, bounds.height - top - 1))
    }

    @objc private func rearranged() { rows.shape = BrowserArrangement(UserDefaults.standard.data(forKey: BrowserArrangement.key)) }

    @objc private func scrolled() {
        rows.scrolled()
        head.offset = scroll.contentView.bounds.minX
    }

    // The divider and column headings sit outside the scroll view. Accept
    // a small overshoot above the first row without intercepting other drags.
    private func aboveFirst(_ info: NSDraggingInfo) -> Bool {
        (info.draggingSource as? BrowserRows) === rows && rows.visibleRect.minY == 0 &&
        convert(info.draggingLocation, from: nil).y <= scroll.frame.minY
    }
    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { draggingUpdated(info) }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation {
        if aboveFirst(info) { return rows.draggingUpdated(info) }
        rows.draggingExited(info)
        return []
    }
    override func draggingExited(_ info: NSDraggingInfo?) { rows.draggingExited(info) }
    override func draggingEnded(_ info: NSDraggingInfo) { rows.draggingEnded(info) }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        aboveFirst(info) && rows.performDragOperation(info)
    }

    private func mark(_ x: CGFloat?) {
        marker.isHidden = x == nil
        if let x { marker.frame = NSRect(x: min(x - 1, bounds.width - 2), y: 0, width: 2, height: bounds.height) }
    }

    override func viewWillMove(toWindow next: NSWindow?) {
        super.viewWillMove(toWindow: next)
        NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
        settle()
        if let next { NotificationCenter.default.addObserver(self, selector: #selector(settle), name: NSWindow.didResignKeyNotification, object: next) }
    }

    @objc private func settle() {
        rows.settle()
        head.settle()
    }
}

final class BrowserScroll: NSScrollView {
    private let rows: BrowserRows

    init(_ rows: BrowserRows) {
        self.rows = rows
        super.init(frame: .zero)
        drawsBackground = false
        hasVerticalScroller = true
        hasHorizontalScroller = true
        autohidesScrollers = true
        horizontalScrollElasticity = .none
        contentView.postsBoundsChangedNotifications = true
        documentView = rows
    }

    required init?(coder: NSCoder) { nil }

    override func tile() {
        super.tile()
        rows.fit()
    }
}

final class BrowserMenuItem: NSMenuItem {
    private let work: () -> Void

    init(_ title: String, checked: Bool = false, enabled: Bool = true, image: NSImage? = nil, _ work: @escaping () -> Void) {
        self.work = work
        super.init(title: title, action: enabled ? #selector(run) : nil, keyEquivalent: "")
        target = self
        state = checked ? .on : .off
        self.image = image
    }

    required init(coder: NSCoder) { fatalError() }
    @objc private func run() { work() }
}

final class BrowserRows: NSView, NSDraggingSource {
    var edits: ((Bool) -> Void)?
    var arranged: ((BrowserSpans) -> Void)?
    var shape: BrowserArrangement { didSet { if shape != oldValue { fit() } } }
    private let lib: Library
    private(set) var spans: BrowserSpans?
    private var cropped = true
    private var rowHeight = CGFloat(RowSize.initial)
    private var camelot = true, colored = false
    private var relation: (String) -> Int = { _ in 0 }
    private var loaded = [String: Int]()
    private var tags = Set<String>()
    private var live = [Int: BrowserRowLayer]()
    private var spare = [BrowserRowLayer]()
    private var folder: String?
    private var refreshed = 0
    private var slide = 0
    private var selection: Int?
    private var anchor: (index: Int, center: Bool)?
    private var kept: CGFloat?
    private var pinch: (size: CGFloat, row: Int?) = (0, nil)
    private var focus: Int?
    private var pointer: NSPoint?
    private var hovered: Int?
    private var press: (event: NSEvent, row: Int, entry: BrowserEntry, column: BrowserColumn?, folder: String)?
    private var playlistDrag: PlaylistDrag?
    private var pending: DispatchWorkItem?
    private var collapse: DispatchWorkItem?
    private var tap: (time: TimeInterval, entry: BrowserEntry, load: BrowserColumn, at: NSPoint)?
    private var editor: (field: BrowserEditor.Field, column: BrowserField, entry: BrowserEntry, ids: Set<String>)?
    private var elements = [Int: (content: BrowserRowLayer.Content, cells: [NSAccessibilityElement])]()
    private var covers: AnyCancellable?
    private var heard: AnyCancellable?
    private let insertion = CALayer(), around = CALayer()

    init(_ lib: Library, _ shape: BrowserArrangement) {
        self.lib = lib
        self.shape = shape
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        insertion.backgroundColor = BrowserInk.ink
        registerForDraggedTypes([.string, .fileURL])
        around.borderColor = BrowserInk.ink
        around.borderWidth = 1
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self))
        covers = StudioCovers.changed.sink { [weak self] paths in
            for row in self?.live.values.map({ $0 }) ?? [] { row.renew(paths) }
        }
        heard = SongPreview.shared.moved.sink { [weak self] in MainActor.assumeIsolated { self?.follow() } }
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override class var isCompatibleWithResponsiveScrolling: Bool { false }

    func show(rowHeight: CGFloat, camelot: Bool, fill: Bool, colored: Bool = false, relation: @escaping (String) -> Int) {
        if self.rowHeight != rowHeight {
            finishEditing()
            keepPlace(for: rowHeight)
            self.rowHeight = rowHeight
            for (n, row) in live { row.frame = frame(of: n) }
            elements = [:]
        }
        self.camelot = camelot
        cropped = fill
        self.colored = colored
        self.relation = relation
        loaded = lib.loaded
        tags = lib.tagged
        if folder != lib.listing {
            settle()
            folder = lib.listing
            if let index = lib.restoredTopIndex { anchor = (index, false) }
            else if let index = lib.selectedIndex { anchor = (index, index != 0) }
        } else if refreshed != lib.refresh.count, !lib.refresh.own {
            slide = lib.refresh.rows
            elements = [:]
        } else if refreshed != lib.refresh.count || selection != lib.selectedIndex, let index = lib.selectedIndex, enclosingScrollView != nil {
            if refreshed != lib.refresh.count { (slide, elements) = (lib.refresh.rows, [:]) }
            fit()
            let seen = visibleRect, row = frame(of: index)
            scrollToVisible(NSRect(x: seen.minX, y: row.minY, width: seen.width, height: row.height))
        }
        refreshed = lib.refresh.count
        selection = lib.selectedIndex
        fit()
        for (n, row) in live { self.fill(row, n) }
        point(pointer)
    }

    func fit() {
        guard let clip = enclosingScrollView?.contentView, clip.bounds.height > 0 else { return }
        let next = BrowserSpans(lib.past.shape(shape, lib.folder), available: clip.bounds.width, fill: cropped), changed = spans != next
        if changed {
            finishEditing()
            spans = next
            elements = [:]
        }
        let size = NSSize(width: max(clip.bounds.width, next.total), height: max(clip.bounds.height, CGFloat(lib.entries.count) * rowHeight))
        if frame.size != size { setFrameSize(size) }
        if changed {
            for (n, row) in live {
                row.frame = frame(of: n)
                fill(row, n)
            }
            arranged?(next)
        }
        if slide != 0 {
            clip.scroll(to: NSPoint(x: clip.bounds.minX, y: clip.bounds.minY + CGFloat(slide) * rowHeight))
            slide = 0
        }
        if let y = kept {
            kept = nil
            if anchor == nil { clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y)) }
        }
        if let target = anchor {
            anchor = nil
            let top = CGFloat(target.index) * rowHeight
            let y = target.center ? top + rowHeight / 2 - clip.bounds.height / 2 : top
            clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y))
        }
        let bounds = clip.constrainBoundsRect(clip.bounds)
        if bounds.origin != clip.bounds.origin { clip.scroll(to: bounds.origin) }
        enclosingScrollView?.reflectScrolledClipView(clip)
        tile(visibleRect)
    }

    private func keepPlace(for next: CGFloat) {
        guard let clip = enclosingScrollView?.contentView, clip.bounds.height > 0 else { return }
        let seen = clip.bounds, place: CGFloat
        if let row = focus ?? lib.selectedIndex.flatMap({ frame(of: $0).intersects(seen) ? $0 : nil }) {
            place = CGFloat(row) + 0.5
        } else { place = seen.minY / rowHeight }
        focus = nil
        kept = seen.minY + place * (next - rowHeight)
    }

    override func magnify(with event: NSEvent) {
        if event.phase.contains(.began) {
            let row = Int(convert(event.locationInWindow, from: nil).y / rowHeight)
            pinch = (0, lib.entries.indices.contains(row) ? row : nil)
        }
        pinch.size += event.magnification
        if abs(pinch.size) >= 0.25 {
            focus = pinch.row
            if !RowSize.step(larger: pinch.size > 0) { focus = nil }
            pinch.size = 0
        }
    }

    func scrolled() {
        tile(visibleRect)
        if lib.listing == folder { lib.topIndex = max(0, Int(visibleRect.minY) / max(1, Int(rowHeight))) }
        if let window, pointer != nil { point(convert(window.mouseLocationOutsideOfEventStream, from: nil)) }
    }

    func settle() {
        finishEditing()
        point(nil)
        press = nil
        tap = nil
        pending?.cancel()
        pending = nil
        collapse?.cancel()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        for row in Array(live.values) + spare { row.scale(window?.backingScaleFactor ?? 2) }
    }

    private func frame(of n: Int) -> NSRect {
        NSRect(x: 0, y: CGFloat(n) * rowHeight, width: bounds.width, height: rowHeight)
    }

    private func tile(_ rect: NSRect) {
        guard spans != nil, rect.height > 0 else { return }
        let first = max(0, Int(rect.minY / rowHeight)), last = min(lib.entries.count, Int((rect.maxY / rowHeight).rounded(.up)))
        for (n, row) in live where n < first || n >= last {
            if editor?.entry == row.content?.entry { finishEditing() }
            live[n] = nil
            spare.append(row)
        }
        guard first < last else {
            for row in spare { row.isHidden = true }
            return
        }
        for n in first..<last where live[n] == nil {
            let row = spare.popLast() ?? make()
            live[n] = row
            row.frame = frame(of: n)
            fill(row, n)
        }
        for row in spare where !row.isHidden { row.isHidden = true }
    }

    private func make() -> BrowserRowLayer {
        let row = BrowserRowLayer()
        row.scale(window?.backingScaleFactor ?? 2)
        row.zPosition = -1
        layer?.addSublayer(row)
        return row
    }

    private func fill(_ row: BrowserRowLayer, _ n: Int) {
        guard let spans, lib.entries.indices.contains(n), let song = lib.tracks[lib.entries[n].track] ?? lib.past.song(lib.entries[n].track) else {
            row.isHidden = true
            return
        }
        row.isHidden = false
        row.opacity = song.id.hasPrefix(PlayedSet.line) ? 0.5 : 1
        let entry = lib.entries[n]
        if let editor, editor.entry == row.content?.entry, entry != editor.entry { finishEditing() }
        row.show(.init(song: song, entry: entry, spans: spans, loaded: loaded[song.id], played: lib.playedSet.contains(song.id),
                       tagged: tags.contains(song.id), doubted: Arrivals.shared.doubted(song, in: lib), camelot: camelot, relation: relation(song.key),
                       editing: editor?.entry == entry ? editor?.column : nil,
                       shared: editor.flatMap { $0.entry != entry && $0.ids.contains(song.id) && lib.selection.rows.contains(n) ? $0.column : nil },
                       facts: spans.factual ? lib.past.facts(entry, lib.folder, lib.catalog.facts[song.id]) : nil,
                       previewing: song.id == SongPreview.shared.song, colored: colored))
        if song.id == SongPreview.shared.song { row.play(at: SongPreview.shared.part) }
        tint(row, n)
    }

    private func follow() {
        let preview = SongPreview.shared
        for (n, row) in live {
            guard let content = row.content, !row.isHidden else { continue }
            let on = content.song.id == preview.song
            if on != content.previewing { fill(row, n) } else if on { row.play(at: preview.part) }
        }
    }

    private func preview(_ entry: BrowserEntry, at x: CGFloat) {
        guard let song = song(entry), let area = spans?.rect(.preview, height: rowHeight) else { return }
        let part = min(1, max(0, (x - area.minX - BrowserRowLayer.margin) / (area.width - 2 * BrowserRowLayer.margin)))
        SongPreview.shared.play(song.id, song.path, song.duration, at: song.duration * Double(part), waits: !Headphones.shared.active)
    }

    private func tint(_ row: BrowserRowLayer, _ n: Int) {
        let picked = lib.selection.rows
        row.tint(picked.contains(n) ? picked.count > 1 && lib.selectedIndex == n ? .primary : .picked : hovered == n ? .hovered : .none)
    }

    private func at(_ point: NSPoint) -> (row: Int, entry: BrowserEntry, column: BrowserColumn?)? {
        guard let spans, point.y >= 0, point.x >= 0, point.x < bounds.width else { return nil }
        let n = Int(point.y / rowHeight)
        guard lib.entries.indices.contains(n) else { return nil }
        var column = spans.column(point.x)
        let y = point.y - CGFloat(n) * rowHeight
        let inside = { (height: CGFloat) in abs(y - self.rowHeight / 2) <= height / 2 }
        if column == nil, point.x >= spans.x[0], point.x < spans.x[0] + spans.width[0] + BrowserSpans.gap { column = .position }
        if column == .art && !cropped && !inside(30) || column == .location && !inside(15) || column == .rating && !inside(31) { column = nil }
        return (n, lib.entries[n], column)
    }

    private func star(_ point: NSPoint) -> Int? {
        guard let hit = at(point), hit.column == .rating, let area = spans?.rect(.rating, height: rowHeight), point.x < area.minX + 85 else { return nil }
        return Int((point.x - area.minX) / 17) + 1
    }

    private func point(_ location: NSPoint?) {
        pointer = location
        let old = hovered
        hovered = location.flatMap { visibleRect.contains($0) ? at($0)?.row : nil }
        guard hovered != old else { return }
        for case let n? in [old, hovered] { if let row = live[n] { tint(row, n) } }
    }

    override func mouseEntered(with event: NSEvent) { point(convert(event.locationInWindow, from: nil)) }
    override func mouseMoved(with event: NSEvent) { point(convert(event.locationInWindow, from: nil)) }
    override func mouseExited(with event: NSEvent) { point(nil) }

    private func starTitle(_ song: Song, _ value: Int) -> String {
        BrowserRating.target(old: song.rating, star: value) == 0 ? "Clear rating" : "Rate \(value) of 5"
    }

    private func song(_ entry: BrowserEntry) -> Song? { lib.tracks[entry.track] }

    private func select(_ entry: BrowserEntry) {
        lib.select(entry)
        if lib.filterFocus { lib.filterFocus = false }
    }

    private func load(_ entry: BrowserEntry, _ deck: Int? = nil) {
        lib.select(entry)
        lib.load(entry.track, to: deck ?? lib.active)
    }

    private func reveal(_ entry: BrowserEntry) {
        guard let song = song(entry) else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: song.path)])
    }

    private func many(_ n: Int?) -> Bool {
        let rows = lib.selection.rows
        return n.map(rows.contains) ?? false && rows.count > 1
    }

    private func targets(_ entry: BrowserEntry) -> [String] {
        many(lib.entries.firstIndex(of: entry)) ? lib.selectedTracks : [entry.track]
    }

    private func rate(_ entry: BrowserEntry, _ star: Int, toggle: Bool = true) {
        guard let song = song(entry) else { return }
        let rating = toggle ? BrowserRating.target(old: song.rating, star: star) : star, ids = targets(entry)
        lib.rate(ids, rating)
    }

    private func colors(_ entry: BrowserEntry, _ song: Song) -> NSMenu {
        let menu = NSMenu()
        TrackMenu.colors(song, targets(entry), lib).forEach(menu.addItem)
        return menu
    }

    private func open(_ column: BrowserColumn, _ n: Int, _ entry: BrowserEntry) {
        let tinted = column == .color
        if let field = column.field { begin(field, entry) } else if tinted, let song = song(entry), let area = spans?.rect(column, height: rowHeight) {
            if !many(n) { select(entry) }
            colors(entry, song).popUp(positioning: nil, at: NSPoint(x: area.minX, y: CGFloat(n + 1) * rowHeight), in: self)
        } else { load(entry) }
    }

    override func mouseDown(with event: NSEvent) {
        guard let hit = at(convert(event.locationInWindow, from: nil)) else { return }
        if event.modifierFlags.contains(.control) { super.mouseDown(with: event); return }
        press = (event, hit.row, hit.entry, hit.column, lib.folder)
    }

    func beginRowDrag(_ row: Int) -> String {
        let id = lib.entries[row].track
        playlistDrag = lib.playlistDrag(from: row)
        return lib.beginDrag(id, many(row) ? lib.selectedTracks : [id])
    }

    override func mouseDragged(with event: NSEvent) {
        guard let press else { return }
        let from = press.event.locationInWindow, to = event.locationInWindow
        guard hypot(to.x - from.x, to.y - from.y) >= 4, let song = song(press.entry) else { return }
        self.press = nil
        guard lib.folder == press.folder, lib.entries.indices.contains(press.row), lib.entries[press.row] == press.entry else { return }
        let payload = beginRowDrag(press.row)
        let item = NSDraggingItem(pasteboardWriter: payload as NSString)
        let image = Self.card(song, live[press.row]?.cover, lib.dragged.count)
        let start = convert(from, from: nil)
        item.setDraggingFrame(NSRect(x: start.x - 20, y: start.y - image.size.height / 2, width: image.size.width, height: image.size.height), contents: image)
        beginDraggingSession(with: [item], event: press.event, source: self)
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication && (lib.folder == TagStore.folder || playlistDrag != nil) ? [.copy, .move] : .copy
    }

    private func row(_ info: NSDraggingInfo) -> Int {
        min(max(Int((convert(info.draggingLocation, from: nil).y / rowHeight).rounded()), 0), lib.entries.count)
    }

    private func files(_ info: NSDraggingInfo) -> AddTarget? {
        guard lib.panel == nil, info.draggingSource == nil, !AddedSongs.files(info.draggingPasteboard).isEmpty else { return nil }
        return lib.addTarget(row(info))
    }

    private func visitor(_ info: NSDraggingInfo) -> (id: String, target: AddTarget)? {
        guard lib.panel == nil, let text = info.draggingPasteboard.string(forType: .string), let id = DeckDropTarget.identifier([text]),
              lib.tracks[id] != nil, text != lib.dragPayload, let target = lib.addTarget(row(info)), target != .collection else { return nil }
        return (id, target)
    }

    private func outline(_ target: AddTarget?) {
        if case .list(_, .some)? = target { around.removeFromSuperlayer() } else if target == nil { around.removeFromSuperlayer() } else {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            around.frame = visibleRect.insetBy(dx: 1, dy: 1)
            layer?.addSublayer(around)
            CATransaction.commit()
        }
    }

    private func gap(_ info: NSDraggingInfo) -> Int? {
        if case .list(_, .some)? = files(info) ?? visitor(info)?.target { return row(info) }
        guard (info.draggingSource as? BrowserRows) === self, lib.manualOrder,
              lib.folder == TagStore.folder || playlistDrag?.folder == lib.folder,
              let payload = lib.dragPayload, info.draggingPasteboard.string(forType: .string) == payload else { return nil }
        return row(info)
    }

    private func mark(_ gap: Int?) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let gap {
            insertion.frame = NSRect(x: 0, y: max(0, CGFloat(gap) * rowHeight - 1), width: bounds.width, height: 2)
            layer?.addSublayer(insertion)
        } else { insertion.removeFromSuperlayer() }
        CATransaction.commit()
    }

    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { draggingUpdated(info) }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation {
        let seen = visibleRect, y = convert(info.draggingLocation, from: nil).y
        if gap(info) != nil, let clip = enclosingScrollView?.contentView, y < seen.minY + 24 || y > seen.maxY - 24 {
            let to = seen.minY + (y < seen.minY + 24 ? -rowHeight : rowHeight) / 2
            clip.scroll(to: NSPoint(x: clip.bounds.minX, y: min(max(to, 0), max(0, bounds.height - clip.bounds.height))))
            enclosingScrollView?.reflectScrolledClipView(clip)
        }
        let gap = gap(info), target = files(info) ?? visitor(info)?.target
        mark(gap)
        outline(target)
        return target != nil ? .copy : gap == nil ? [] : .move
    }
    override func draggingExited(_ info: NSDraggingInfo?) { mark(nil); outline(nil) }
    override func draggingEnded(_ info: NSDraggingInfo) { mark(nil); outline(nil) }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        if let target = files(info) {
            mark(nil)
            outline(nil)
            return lib.addFiles(AddedSongs.files(info.draggingPasteboard), to: target)
        }
        if let (id, target) = visitor(info) {
            mark(nil)
            outline(nil)
            if case .list(let shelf, let place) = target { lib.add([id], to: shelf, at: place) } else { lib.addTags([id]) }
            lib.selectTracks([id])
            return true
        }
        let place = gap(info)
        mark(nil)
        guard let gap = place else { return false }
        if let playlistDrag { return lib.movePlaylistRows(playlistDrag, to: gap) }
        guard lib.folder == TagStore.folder else { return false }
        lib.moveTags(lib.dragged, to: gap)
        return true
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        playlistDrag = nil
        if operation.isEmpty, lib.sort != "Order" || lib.reversed, let window,
           visibleRect.contains(convert(window.convertPoint(fromScreen: screenPoint), from: nil)), lib.editablePlaylist {
            lib.hint("Click # for playlist order before moving tracks.")
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [lib, payload = lib.dragPayload] in lib.endDrag(payload) }
        point(window.map { convert($0.mouseLocationOutsideOfEventStream, from: nil) })
    }

    static func card(_ song: Song, _ cover: CGImage?, _ count: Int = 1) -> NSImage {
        let view = HStack(spacing: 10) {
            Group {
                if let cover { Image(decorative: cover, scale: 2).resizable().scaledToFill() }
                else { Image(systemName: "music.note").foregroundStyle(Theme.tertiary) }
            }.frame(width: 30, height: 30).background(Theme.fill).clipShape(RoundedRectangle(cornerRadius: 4))
            VStack(alignment: .leading) { Text(song.title).fontWeight(.medium); Text(song.artist).foregroundStyle(Theme.secondary) }
            if count > 1 {
                Text(count.formatted()).font(.system(size: 12, weight: .semibold).monospacedDigit()).foregroundStyle(.black)
                    .padding(.horizontal, 7).frame(minWidth: 22, minHeight: 22).background(Capsule(style:.circular).fill(.white)).fixedSize()
            }
        }.lineLimit(1).frame(maxWidth: 280, alignment: .leading).padding(10).background(.black).foregroundStyle(.white)
            .font(.system(size: 13.5))
        let renderer = ImageRenderer(content: view)
        renderer.scale = 2
        return renderer.nsImage ?? NSImage(size: NSSize(width: 1, height: 1))
    }

    override func mouseUp(with event: NSEvent) {
        guard let press else { return }
        self.press = nil
        let location = convert(event.locationInWindow, from: nil)
        guard let hit = at(location), hit.entry == press.entry else { return }
        let keys = press.event.modifierFlags
        if keys.contains(.shift) || keys.contains(.command) {
            tap = nil
            if keys.contains(.shift) { lib.extendSelection(to: hit.row) } else { lib.toggleSelection(hit.row) }
            if lib.filterFocus { lib.filterFocus = false }
            return
        }
        if keys.contains(.option), hit.column == press.column, let song = song(hit.entry), QuickBar.takes(hit.column) {
            tap = nil
            if !many(hit.row) { select(hit.entry) }
            lib.quick.like(hit.column, song)
            return
        }
        let ends = [hit.column, press.column], held = many(hit.row)
        let column = ends[0] == ends[1] ? hit.column : ends == [.position, .preview] || ends == [.preview, .position] ? .preview : nil
        let star = column == .rating ? star(location) : nil
        if let column, column != .tag, column != .rating || star != nil, doubled(event, hit.entry, column == .position ? .preview : column) {
            collapse?.cancel()
            pending?.cancel()
            if let star { rate(hit.entry, star, toggle: false) } else { open(column, hit.row, hit.entry) }
            return
        }
        if let star {
            if !held { select(hit.entry) }
            rate(hit.entry, star)
            return
        }
        lib.past.jump(hit.entry.position)
        if held {
            let state = lib.selection.state
            let work = DispatchWorkItem { [weak self] in
                if self?.lib.selection.state == state { self?.select(hit.entry) }
            }
            collapse = work
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.tapWindow(column), execute: work)
        } else { select(hit.entry) }
        if ends == [.preview, .preview] { preview(hit.entry, at: location.x) }
        else if ends == [.position, .position], live[hit.row]?.content?.previewing == true { SongPreview.shared.stop() }
        if column == .location {
            pending?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.reveal(hit.entry) }
            pending = work
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.tapWindow(column), execute: work)
        }
    }

    private static func tapWindow(_ column: BrowserColumn?) -> Double { column?.field == nil && column != .rating ? 0.35 : 0.5 }

    private func doubled(_ event: NSEvent, _ entry: BrowserEntry, _ area: BrowserColumn) -> Bool {
        let at = event.locationInWindow
        if let last = tap, last.entry == entry, last.load == area, event.timestamp - last.time <= Self.tapWindow(area),
           area != .preview || hypot(at.x - last.at.x, at.y - last.at.y) <= 6 {
            tap = nil
            return true
        }
        tap = (event.timestamp, entry, area, at)
        return false
    }

    private func begin(_ column: BrowserField, _ entry: BrowserEntry) {
        finishEditing()
        guard let n = lib.entries.firstIndex(of: entry), let row = live[n], let song = row.content?.song, row.content?.entry == entry,
              let place = spans?.columns.first(where: { $0.field == column }), let cell = spans?.rect(place, height: rowHeight) else { return }
        let ids = column.single ? [entry.track] : targets(entry)
        lib.lead(n)
        if lib.filterFocus { lib.filterFocus = false }
        let camelot = camelot
        let field = BrowserEditor.field(column, column.text(song, camelot: camelot), BrowserRowLayer.face(place).font, count: ids.count) { [weak self] draft in
            self?.close(entry)
            if let self, let draft { column.save(draft, original: song, ids: ids, camelot: camelot, in: self.lib) }
        }
        editor = (field, column, entry, ids.count > 1 ? Set(ids) : [])
        for (n, row) in live { fill(row, n) }
        let height = field.intrinsicContentSize.height
        let x = cell.minX - 2 + (column == .genre ? 12 : 0)
        field.frame = NSRect(x: x, y: CGFloat(n) * rowHeight + cell.midY - height / 2, width: cell.maxX - 2 - x, height: height)
        edits?(true)
        addSubview(field)
    }

    private func close(_ entry: BrowserEntry) {
        guard let current = editor, current.entry == entry else { return }
        editor = nil
        current.field.alphaValue = 0
        DispatchQueue.main.async { current.field.removeFromSuperview() }
        for (n, row) in live { fill(row, n) }
        edits?(false)
    }

    func finishEditing() {
        guard let current = editor else { return }
        if let text = current.field.currentEditor() { current.field.end(text.string) } else { current.field.end(nil) }
    }

    func nudge(_ x: CGFloat, _ width: CGFloat) {
        guard let clip = enclosingScrollView?.contentView else { return }
        let step: CGFloat = x < 24 ? -16 : x > width - 24 ? 16 : 0
        let to = min(max(clip.bounds.minX + step, 0), max(0, bounds.width - clip.bounds.width))
        guard to != clip.bounds.minX else { return }
        clip.scroll(to: NSPoint(x: to, y: clip.bounds.minY))
        enclosingScrollView?.reflectScrolledClipView(clip)
    }

    func fitted(_ column: BrowserColumn) -> CGFloat {
        live.values.compactMap(\.content).map { BrowserRowLayer.ideal(column, $0) }.max() ?? 0
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let hit = at(convert(event.locationInWindow, from: nil)), let song = song(hit.entry) else {
            guard lib.addTarget != nil else { return nil }
            let menu = NSMenu()
            menu.addItem(BrowserMenuItem("Add tracks…") { [lib] in MainActor.assumeIsolated { lib.chooseSongs() } })
            return menu
        }
        return menu(hit.entry, song, at: hit.row)
    }

    func menu(_ entry: BrowserEntry, _ song: Song, at row: Int? = nil) -> NSMenu {
        let ids = targets(entry), all = many(row ?? lib.entries.firstIndex(of: entry))
        let menu = TrackMenu(lib: lib, song: song, ids: ids, entries: all ? lib.picked : [entry], select: { [lib] in if ids.count == 1 { lib.select(entry) } }).build()
        if let row, let layer, !lib.selection.rows.contains(row) { menu.mark(frame(of: row).intersection(visibleRect), on: layer) }
        return menu
    }

    func openMenu(at row: Int? = nil) -> Bool {
        finishEditing()
        guard let n = row ?? lib.selectedIndex, lib.entries.indices.contains(n), let song = song(lib.entries[n]) else { return false }
        let area = frame(of: n)
        scrollToVisible(area)
        TrackMenu.show(menu(lib.entries[n], song, at: n), nil, NSPoint(x: visibleRect.minX + 60, y: area.maxY), self)
        return true
    }

    override func showContextMenuForSelection(_ sender: Any?) { _ = openMenu() }

    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? {
        elements = elements.filter { live[$0.key] != nil }
        var output = [NSAccessibilityElement]()
        for n in live.keys.sorted() {
            guard let row = live[n], !row.isHidden, let content = row.content else { continue }
            if elements[n]?.content != content { elements[n] = (content, describe(n, content)) }
            let picked = lib.selection.rows.contains(n)
            for cell in elements[n]!.cells { cell.setAccessibilitySelected(picked) }
            output.append(contentsOf: elements[n]!.cells)
        }
        return output
    }

    private func describe(_ n: Int, _ content: BrowserRowLayer.Content) -> [NSAccessibilityElement] {
        guard let spans else { return [] }
        let song = content.song, entry = content.entry, top = CGFloat(n) * rowHeight
        func cell(_ role: NSAccessibility.Role, _ area: NSRect, _ label: String?, _ value: String?, _ act: (() -> Void)? = nil) -> BrowserCell {
            let cell = BrowserCell()
            cell.setAccessibilityParent(self)
            cell.setAccessibilityRole(role)
            cell.setAccessibilityFrameInParentSpace(area.offsetBy(dx: 0, dy: top))
            cell.setAccessibilityLabel(label)
            cell.setAccessibilityValue(value)
            cell.act = act
            cell.choose = { [weak self] in _ = self?.openMenu(at: n) }
            return cell
        }
        return spans.columns.flatMap { column -> [NSAccessibilityElement] in
            guard let area = spans.rect(column, height: rowHeight) else { return [] }
            if let field = column.field {
                let match = column == .key && content.relation != 0 ? " · " + content.matchDescription : ""
                return [cell(.button, area, field.rawValue + match, field.text(song, camelot: camelot)) { [weak self] in self?.begin(field, entry) }]
            }
            switch column {
            case .position:
                if content.previewing { return [cell(.button, area, "Stop preview", nil) { SongPreview.shared.stop() }] }
                return [cell(.staticText, area, nil, content.positionText)]
            case .preview: return [cell(.button, area, content.previewing ? "Stop preview" : "Preview", song.cueWords) { song.preview() }]
            case .art:
                let art = cell(.button, area, "Change cover for " + song.title, nil) { [lib] in TrackArt.choose(for: song, in: lib) }
                return content.played ? [art, cell(.image, area, "Played this session", nil)] : [art]
            case .rating:
                return (1...5).map { value in
                    cell(.button, NSRect(x: area.minX + CGFloat(value - 1) * 17, y: rowHeight / 2 - 15.5, width: 17, height: 31),
                         starTitle(song, value) + " · " + song.title, "\(song.rating) of 5") { [weak self] in self?.rate(entry, value) }
                }
            case .location:
                let place = cell(.button, area, song.path, nil) { [weak self] in self?.reveal(entry) }
                place.setAccessibilityHelp("Show in Finder")
                return [place]
            case .color:
                return [cell(.button, area, column.name, content.text(column)) { [weak self] in self?.open(column, n, entry) }]
            case .tag: return content.tagged ? [cell(.image, area, "In the Tag List", nil)] : []
            default: return [cell(.staticText, area, column.name, content.text(column))]
            }
        }
    }
}

final class BrowserCell: NSAccessibilityElement {
    var act, choose: (() -> Void)?

    override func accessibilityPerformPress() -> Bool {
        guard let act else { return false }
        act()
        return true
    }

    override func accessibilityPerformShowMenu() -> Bool {
        guard let choose else { return false }
        choose()
        return true
    }
}

extension Song {
    @MainActor func preview() {
        SongPreview.shared.toggle(id, path, duration, at: hot["A"] ?? hot.values.min() ?? 0)
    }
}

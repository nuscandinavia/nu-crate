import AppKit
import SwiftUI
import StudioKit

@MainActor struct TrackMenu {
    let lib: Library
    let song: Song
    let ids: [String]
    var entries = [BrowserEntry]()
    var deck: Int?
    var state = AnalysisState.now
    var select: () -> Void = {}

    static var board = NSPasteboard.general
    static var show: (NSMenu, NSEvent?, NSPoint, NSView) -> Void = { menu, event, point, view in
        if let event { NSMenu.popUpContextMenu(menu, with: event, for: view) } else { menu.popUp(positioning: nil, at: point, in: view) }
    }
    private var one: Bool { ids.count == 1 }
    private var tracks: String { trackCount(ids.count) }

    func build() -> TrackMenuPanel {
        let menu = TrackMenuPanel()
        for group in [decks, analysis, details, lists, file, removal] where !group.isEmpty {
            if !menu.items.isEmpty { menu.addItem(.separator()) }
            group.forEach(menu.addItem)
        }
        return menu
    }

    private func item(_ title: String, unless reason: String? = nil, about: String? = nil, _ work: @escaping @MainActor () -> Void) -> NSMenuItem {
        let item = BrowserMenuItem(title, enabled: reason == nil) { MainActor.assumeIsolated(work) }
        guard let reason = reason ?? about else { return item }
        if #available(macOS 14.4, *) { item.subtitle = reason } else { item.toolTip = reason }
        return item
    }

    private func branch(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: ""), list = NSMenu()
        items.forEach(list.addItem)
        item.submenu = list
        return item
    }

    private var decks: [NSMenuItem] {
        guard one else { return [] }
        let held = UserDefaults.standard.bool(forKey: LoadLock.key)
        var items = lib.visible.filter { $0.number != deck }.map { unit in
            item("Load on deck \(unit.number)", unless: held && unit.playing ? "This deck is playing." : nil) {
                select()
                lib.load(song.id, to: unit.number)
            }
        }
        if let from = lib.visible.first(where: { $0.loaded && $0.recording == song.recording && (deck ?? $0.number) == $0.number }) {
            let to = lib.units[from.number.isMultiple(of: 2) ? from.number - 2 : from.number]
            if !to.playing {
                items.append(item("Instant double on deck \(to.number)") { if lib.load(song.id, to: to.number) { to.double(from: from) } })
            }
        }
        items.append(item(SongPreview.shared.song == song.id ? "Stop preview" : "Preview") {
            select()
            song.preview()
        })
        if entries.isEmpty { items.append(item("Show in list", reveal)) }
        return items
    }

    private var analysis: [NSMenuItem] {
        let work = Analyses.shared, queue = ReviewQueue.shared
        let busy = Set(state.waiting + [state.current].compactMap { $0 }), held = Set(state.results.map(\.id))
        let ready = ids.filter(held.contains), fresh = ids.filter { !busy.contains($0) && !held.contains($0) }
        var items = [NSMenuItem]()
        if !ready.isEmpty {
            let many = one ? "" : " for " + trackCount(ready.count)
            let lost = state.results.filter { ready.contains($0.id) }.compactMap(\.lost).reduce(CueLoss(), +).words
            items.append(item("Use new cues" + many, about: lost) { work.use(ready, in: lib) })
            items.append(item("Discard new cues" + many) { work.discard(ready) })
        }
        if !fresh.isEmpty {
            items.append(analyze(fresh, work))
        }
        items.append(item(one ? "Analyze key" : "Analyze key for " + tracks, unless: AnalysisEngine.absent ?? (AnalysisSettings.on(AnalysisSettings.enabled) ? nil : "Local analysis is off in Settings › Analysis.")) {
            work.keys.start(ids, in: lib)
        })
        if !busy.isDisjoint(with: ids) {
            let left = busy.count
            items.append(item(left > 1 ? "Cancel analysis of " + trackCount(left) : "Cancel analysis") { work.cancel() })
        }
        if Stems.shared.on { items.append(item(one ? "Prepare stems" : "Prepare stems for \(tracks)") { lib.prepareStems(ids) }) }
        let songs = ids.compactMap { lib.tracks[$0] }, unsent = songs.filter { !queue.contains($0) }
        if unsent.isEmpty {
            items.append(item(one ? "Remove from review" : "Remove \(tracks) from review") { queue.remove(ids, in: lib) })
        } else {
            items.append(item(one ? "Send to review" : "Send \(trackCount(unsent.count)) to review") { queue.add(unsent, in: lib) })
        }
        return items
    }

    private func analyze(_ ids: [String], _ work: Analyses) -> NSMenuItem {
        item(one ? "Analyze track" : "Analyze " + trackCount(ids.count), unless: work.blocked(ids, in: lib)) { work.start(ids, in: lib) }
    }

    private func reveal() {
        guard entries.isEmpty else { return select() }
        if !lib.rows.contains(song.id) { lib.choose("all") }
        lib.selected = song.id
        if lib.selectedTracks != ids { lib.selectTracks(ids) }
    }

    private func information() {
        reveal()
        UserDefaults.standard.set(false, forKey: "studio.match.open")
        lib.inspector = true
    }

    private var rating: NSMenuItem {
        let same = ids.allSatisfy { lib.tracks[$0]?.rating == song.rating }
        return branch(one ? "Rating" : "Rating for " + tracks, (0...5).map { n in
            let stars = BrowserMenuItem(n == 0 ? "None" : String(repeating: "★", count: n), checked: same && song.rating == n) { lib.rate(ids, n) }
            if n > 0 { stars.setAccessibilityLabel("\(n) of 5") }
            return stars
        })
    }

    private var details: [NSMenuItem] {
        var items = [item("Track information", information), item(one ? "Edit metadata…" : "Edit metadata for \(tracks)…") {
            information()
            lib.editTags(ids)
        }, rating]
        if one {
            items.append(item("Find matching tracks") {
                select()
                MatchFocus.shared.track = song.id
                UserDefaults.standard.set(true, forKey: "studio.match.open")
                lib.inspector = true
            })
        }
        items.append(branch(one ? "BPM" : "BPM for " + tracks, [("½×", 0.5), ("2×", 2)].map { name, factor in
            let fits = ids.filter { lib.tracks[$0].map { $0.bpm > 0 && !$0.changing && (20...400).contains($0.bpm * factor) } ?? false }
            let result = one && !fits.isEmpty ? " · " + (song.bpm * factor).formatted(.number.precision(.fractionLength(0...2))) : ""
            return BrowserMenuItem(name + result, enabled: !fits.isEmpty) { lib.patchInfo(ids: fits) { $0.bpm *= factor } }
        }))
        items.append(branch(one ? "Color" : "Color for " + tracks, Self.colors(song, ids, lib)))
        if !lib.mytags.tags.isEmpty { items.append(branch(one ? MyTags.name : MyTags.name + " for " + tracks, Self.tags(ids, lib))) }
        items.append(item(one ? "Change cover…" : "Change cover for \(tracks)…") {
            select()
            TrackArt.choose(for: song, in: lib, ids: ids)
        })
        let changed = ids.filter { lib.tracks[$0]?.artOverride != nil }
        if !changed.isEmpty {
            items.append(item(one ? "Restore original cover" : "Restore cover for " + trackCount(changed.count)) {
                lib.patchInfo(ids: changed) { $0.artOverride = nil }
            })
        }
        return items
    }

    private var lists: [NSMenuItem] {
        let missing = ids.filter { lib.tracks[$0] != nil && !lib.tagged.contains($0) }
        let tag = missing.isEmpty ? "Remove \(one ? "" : tracks + " ")from Tag List" : "Add \(one ? "" : trackCount(missing.count) + " ")to Tag List"
        var items = [item(tag) { lib.toggleTags(ids) }]
        items.append(branch(one ? "Add to playlist" : "Add \(tracks) to playlist", SongLists.menu(ids, lib)))
        if deck == nil, !entries.isEmpty, lib.entries.count > 1, !one || lib.folder != "all" {
            items.append(item(one ? "\(PlayingOrder.name) from this track" : "\(PlayingOrder.name) for \(tracks)") {
                lib.playingOrder.start(lib, first: one ? entries[0] : nil, chosen: entries)
            })
        }
        items += UsbModel.menu(ids, lib).map { name, work in item(name, work) }
        return items
    }

    private var removal: [NSMenuItem] {
        guard deck == nil else { return [] }
        var items = [NSMenuItem]()
        if let shelf = lib.shelf, !entries.isEmpty {
            items.append(item("Remove from playlist", unless: shelf.kind == 4 ? "Its rules decide what is in it." : nil) { lib.removeEntries(entries) })
        }
        items.append(item("Remove from collection…") { lib.askRemoval(ids) })
        return items
    }

    private var file: [NSMenuItem] {
        let songs = ids.compactMap { lib.tracks[$0] }
        var items = [item(one ? "Copy title and artist" : "Copy \(tracks) as text") {
            Self.board.clearContents()
            Self.board.setString(songs.map { [$0.artist, $0.title].filter { !$0.isEmpty }.joined(separator: " - ") }.joined(separator: "\n"), forType: .string)
        }]
        if one {
            items.append(item("Show in Finder", unless: FileManager.default.fileExists(atPath: song.path) ? nil : "The file is missing.") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: song.path)])
            })
        }
        if let files = lib.files, !songs.isEmpty {
            items.append(item(one ? "Write metadata to file" : "Write metadata for " + tracks) { files.write(ids, in: lib) })
            items.append(item(one ? "Reload metadata from file" : "Reload metadata for " + tracks) { files.reload(ids, in: lib) })
        }
        return items
    }

    static func colors(_ song: Song, _ ids: [String], _ lib: Library) -> [NSMenuItem] {
        let same = ids.allSatisfy { lib.tracks[$0]?.color == song.color }
        return TrackPalette.order.map { i in
            let name = TrackPalette.names[i]
            let dot = NSImage(size: NSSize(width: 12, height: 12), flipped: false) { area in
                NSColor(cgColor: BrowserInk.palette[i])?.setFill()
                NSBezierPath(ovalIn: area.insetBy(dx: 1, dy: 1)).fill()
                return true
            }
            return BrowserMenuItem(name, checked: same && song.color == i, image: dot) {
                lib.patchInfo(ids: ids) { track in
                    track.color = i
                    track.style = nil
                }
            }
        }
    }

    static func open(in window: NSWindow) -> Bool {
        func find(_ view: NSView) -> BrowserRows? { view as? BrowserRows ?? view.subviews.lazy.compactMap(find).first }
        return window.contentView.flatMap(find)?.openMenu() ?? false
    }
}

final class TrackMenuPanel: NSMenu, NSMenuDelegate {
    private var mark: (ring: CALayer, host: CALayer)?

    func mark(_ area: CGRect, on host: CALayer) {
        let ring = CALayer()
        ring.frame = area.insetBy(dx: 1.5, dy: 1.5)
        ring.cornerRadius = 5
        ring.cornerCurve = .continuous
        ring.borderWidth = 1
        ring.borderColor = CGColor(gray: 0.75, alpha: 1)
        mark = (ring, host)
        delegate = self
    }

    func menuWillOpen(_ menu: NSMenu) { if let mark { mark.host.addSublayer(mark.ring) } }
    func menuDidClose(_ menu: NSMenu) { mark?.ring.removeFromSuperlayer() }
}

extension EnvironmentValues {
    private struct Key: EnvironmentKey { static let defaultValue: Library? = nil }
    var trackMenu: Library? {
        get { self[Key.self] }
        set { self[Key.self] = newValue }
    }
}

struct DeckTrackMenu: ViewModifier {
    let id: String
    let number: Int
    @Environment(\.trackMenu) private var lib

    func body(content: Content) -> some View {
        content.background(Target { [lib, id, number] _ in
            guard let lib, let song = lib.song(on: lib.units[number - 1]), song.id == id else { return nil }
            return TrackMenu(lib: lib, song: song, ids: [id], deck: number).build()
        })
    }

    struct Target: NSViewRepresentable {
        let menu: (NSPoint) -> NSMenu?

        final class Area: NSView {
            var make: ((NSPoint) -> NSMenu?)?
            private var mouse: Any?
            override var isFlipped: Bool { true }
            override func hitTest(_ point: NSPoint) -> NSView? { nil }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                if let mouse { NSEvent.removeMonitor(mouse); self.mouse = nil }
                guard window != nil else { return }
                mouse = NSEvent.addLocalMonitorForEvents(matching: [.rightMouseDown, .leftMouseDown]) { [weak self] event in
                    guard let self, event.type == .rightMouseDown || event.modifierFlags.contains(.control), event.window === self.window,
                          self.window?.attachedSheet == nil else { return event }
                    let point = self.convert(event.locationInWindow, from: nil)
                    guard self.bounds.contains(point), self.visibleRect.contains(point), let menu = self.make?(point) else { return event }
                    TrackMenu.show(menu, event, .zero, self)
                    return nil
                }
            }

            deinit { if let mouse { NSEvent.removeMonitor(mouse) } }
        }

        func makeNSView(context: Context) -> Area { Area() }
        func updateNSView(_ view: Area, context: Context) { view.make = menu }
    }
}

import AppKit
import SwiftUI
import StudioKit

final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

private struct Picture: View {
    let menu: NSMenu
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(menu.items.enumerated()), id: \.offset) { _, item in
                if item.isSeparatorItem { Rectangle().fill(.white.opacity(0.14)).frame(height: 1).padding(.horizontal, 14).padding(.vertical, 5) } else {
                    HStack(spacing: 6) {
                        Text(item.state == .on ? "✓" : "").frame(width: 12)
                        if let image = item.image { Image(nsImage: image) }
                        VStack(alignment: .leading, spacing: 1) {
                            Text(item.title)
                            if #available(macOS 14.4, *), let note = item.subtitle { Text(note).font(.system(size: 11)).foregroundStyle(.white.opacity(0.45)) }
                        }
                        Spacer(minLength: 24)
                        if item.submenu != nil { Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).foregroundStyle(.white.opacity(0.6)) }
                    }.foregroundStyle(.white.opacity(item.isEnabled || item.submenu != nil ? 0.92 : 0.35)).padding(.horizontal, 8).padding(.vertical, 3)
                }
            }
        }.font(.system(size: 13)).padding(6).frame(minWidth: 220).fixedSize().background(RoundedRectangle(cornerRadius: 9).fill(Color(white: 0.17))).padding(12).background(.black)
    }
}

@main struct Menus {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        defer { UserDefaults.standard.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        TrackMenu.board = NSPasteboard(name: .init("nu.bench.menus"))
        let out = CommandLine.arguments.last!
        let lib = try Library(), work = Analyses.shared, queue = ReviewQueue.shared
        lib.choose("all")
        var failures = 0
        func check(_ name: String, _ ok: Bool, _ detail: String = "") {
            if !ok { failures += 1 }
            print(ok ? "ok  " : "FAIL", name, detail)
        }
        let size = NSSize(width: 1500, height: 946)
        let host = NSHostingView(rootView: StudioHome(lib: lib))
        host.safeAreaRegions = []
        let window = KeyWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        func pump(_ t: Double = 0.1) {
            let end = Date().addingTimeInterval(t)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004)); host.layoutSubtreeIfNeeded(); CATransaction.flush() }
        }
        func write(_ view: NSView, _ name: String) {
            let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        }
        func picture(_ menu: NSMenu, _ name: String) {
            let view = NSHostingView(rootView: Picture(menu: menu).preferredColorScheme(.dark))
            let rig = Rig(Picture(menu: menu).preferredColorScheme(.dark), view.fittingSize)
            rig.settle(6)
            write(rig.root, name)
        }
        func find<V: NSView>(_ type: V.Type, _ v: NSView) -> V? { v as? V ?? v.subviews.lazy.compactMap { find(type, $0) }.first }
        pump(2)
        let rows = find(BrowserPane.self, host)!.rows
        func menu(_ n: Int, right: Bool = false) -> NSMenu {
            let entry = lib.entries[n]
            return rows.menu(entry, lib.tracks[entry.track]!, at: right ? n : nil)
        }
        func titles(_ menu: NSMenu) -> [String] { menu.items.filter { !$0.isSeparatorItem }.map(\.title) }
        func item(_ menu: NSMenu, _ title: String) -> NSMenuItem? { menu.items.first { $0.title == title } }
        func press(_ menu: NSMenu, _ title: String, _ inner: String? = nil) {
            guard var found = item(menu, title) else { check("find " + title, false, "\(titles(menu))"); return }
            if let inner { guard let next = found.submenu.flatMap({ item($0, inner) }) else { check("find " + inner, false); return }; found = next }
            guard let action = found.action else { check("enabled " + title, false); return }
            app.sendAction(action, to: found.target, from: found)
            pump()
        }
        func ids(_ list: some Sequence<Int>) -> [String] { list.map { lib.entries[$0].track } }

        for deck in lib.units { deck.pause() }
        lib.select(lib.entries[4]); pump()
        let one = menu(8), id = lib.entries[8].track, song = lib.tracks[id]!
        print("     one:", titles(one).joined(separator: " | "))
        check("one track", titles(one) == ["Load on deck 1", "Load on deck 2", "Preview", "Analyze track", "Analyze key", "Send to review", "Track information", "Edit metadata…", "Rating", "Find matching tracks", "BPM", "Color", "My Tag",
                                           "Change cover…", "Add to Tag List", "Add to playlist", "Export to USB…", "Copy title and artist", "Show in Finder", "Remove from collection…"])
        check("everything in it works", one.items.allSatisfy { $0.isSeparatorItem || $0.submenu != nil || $0.action != nil || AnalysisEngine.absent != nil && $0.title.hasPrefix("Analyze") })
        picture(one, "one")
        press(one, "Load on deck 2")
        check("load on deck 2", lib.units[1].id == id && lib.selected == id)
        let loaded = menu(8)
        check("a loaded track offers a double", titles(loaded)[2] == "Instant double on deck 1", "\(titles(loaded).prefix(4))")
        lib.units[1].seek(50)
        press(loaded, "Instant double on deck 1")
        check("and doubles", lib.units[0].id == id && abs(lib.units[0].position - 50) < 0.1, "\(lib.units[0].position)")

        UserDefaults.standard.set(true, forKey: "studio.protectPlaying")
        lib.units[1].playPause(); pump(0.2)
        let held = item(menu(9), "Load on deck 2")!
        var reason = ""
        if #available(macOS 14.4, *) { reason = held.subtitle ?? "" }
        check("a playing deck says why it refuses", held.action == nil && reason == "This deck is playing.", reason)
        lib.units[1].pause(); pump(0.2)
        UserDefaults.standard.set(false, forKey: "studio.protectPlaying")

        press(menu(8), "Track information")
        check("track information", lib.inspector && UserDefaults.standard.bool(forKey: "studio.match.open") == false)
        let far = lib.entries[12].track, model = MatchModel(lib)
        lib.folder = "all"; model.follow(0); pump(0.8)
        let before = model.result.reference
        press(menu(12), "Find matching tracks"); pump(0.6)
        check("matching starts from a track that is on no deck", model.result.reference?.id == far && model.result.reference?.deck == 0 && !model.result.rows.isEmpty
              && !model.result.ids.contains(far), "\(model.result.rows.count)")
        check("and loads on a free deck", (1...lib.count).contains(model.target(from: 0)))
        write(host, "matching")
        press(menu(8), "Find matching tracks"); pump(0.4)
        check("a loaded track keeps the tempo of its deck", (1...2).contains(model.result.reference?.deck ?? 0))
        lib.inspector = false; pump(0.8)
        check("closing the panel follows the decks again", MatchFocus.shared.track == nil && model.result.reference?.deck == before?.deck)
        press(menu(8), "Rating", "★★★★")
        check("rating", lib.tracks[id]!.rating == 4)
        check("the rating is marked", item(item(menu(8), "Rating")!.submenu!, "★★★★")!.state == .on)
        press(menu(8), "Rating", "None")
        check("rating cleared", lib.tracks[id]!.rating == 0)
        let blue = titles(item(menu(8), "Color")!.submenu!).first { $0 == "Blue" || $0.hasPrefix("Blue · ") } ?? "Blue"
        press(menu(8), "Color", blue)
        check("color", lib.tracks[id]!.color == TrackPalette.names.firstIndex(of: "Blue"))
        press(menu(8), "Copy title and artist")
        check("copy", TrackMenu.board.string(forType: .string) == "\(song.artist) - \(song.title)")
        press(menu(8), "Add to Tag List")
        check("tag", lib.tagList == [id] && titles(menu(8)).contains("Remove from Tag List"))
        press(menu(8), "Remove from Tag List")
        press(menu(8), "Send to review")
        check("send to review", queue.contains(song) && lib.message == "1 track is marked in Changes.", lib.message)
        press(menu(8), "Remove from review")
        check("remove from review", queue.items.isEmpty)
        lib.message = ""

        press(menu(8), "Add to playlist", "New playlist…")
        check("new playlist opens with the track", lib.panel == .create && PlaylistDraft.ids == [id])
        lib.panel = nil; pump(0.8)
        PlaylistDraft.ids = []
        lib.custom = [Shelf(id: "bench", name: "Bench", parent: "root", order: 0, kind: 0, ids: ids(20...25), unavailable: false)]
        press(menu(8), "Add to playlist", "Bench")
        check("add to playlist", lib.custom[0].ids.last == id)

        PlaylistDraft.renamed = lib.custom[0]
        let name = Rig(StudioSheet(lib: lib, panel: .create).environmentObject(StudioTiming()), NSSize(width: 450, height: 145))
        name.settle(20); write(name.root, "rename")
        PlaylistDraft.renamed = nil
        lib.custom.append(Shelf(id: "gone", name: "Gone", parent: "root", order: 0, kind: 0, ids: [id], unavailable: false))
        lib.choose("gone"); pump(0.2)
        ShelfMenu.delete(lib.custom[1], in: lib)
        check("deleting the open playlist goes back to all tracks", lib.custom.map(\.id) == ["bench"] && lib.folder == "all" && lib.tracks[id] != nil, lib.message)

        rows.window?.makeFirstResponder(nil)
        lib.selectTracks(ids(2...4)); pump()
        let three = menu(3)
        print("     three:", titles(three).joined(separator: " | "))
        check("three tracks", titles(three) == ["Analyze 3 tracks", "Analyze key for 3 tracks", "Send 3 tracks to review", "Track information", "Edit metadata for 3 tracks…", "Rating for 3 tracks", "BPM for 3 tracks", "Color for 3 tracks", "My Tag for 3 tracks",
                                               "Change cover for 3 tracks…", "Restore cover for 1 track", "Add 3 tracks to Tag List", "Add 3 tracks to playlist", "Playing order for 3 tracks", "Export 3 tracks to USB…", "Copy 3 tracks as text", "Remove from collection…"])
        picture(three, "three")
        press(three, "Send 3 tracks to review")
        check("three wait", queue.items.map(\.id) == ids(2...4) && lib.message == "3 tracks are marked in Changes.", lib.message)
        lib.select(lib.entries[3]); pump()
        check("each knows it is there", titles(menu(3)).contains("Remove from review") && titles(menu(5)).contains("Send to review"))
        lib.selectTracks(ids(4...6)); pump()
        check("only the missing ones are sent", titles(menu(5)).contains("Send 2 tracks to review"))
        lib.selectTracks(ids(2...4)); pump()
        press(menu(3), "Remove 3 tracks from review")
        check("removed together", queue.items.isEmpty)
        let outside = menu(6, right: true) as! TrackMenuPanel
        check("a row outside the selection acts alone", titles(outside).contains("Load on deck 1") && lib.selection.rows.count == 3)
        outside.menuWillOpen(outside); pump(0.3); write(host, "outside")
        outside.menuDidClose(outside)

        lib.choose("bench"); pump(0.3)
        lib.selectTracks(ids(1...2)); pump()
        let shelf = menu(1)
        check("own playlists can lose tracks", titles(shelf).suffix(2) == ["Remove from playlist", "Remove from collection…"], "\(titles(shelf))")
        press(shelf, "Remove from playlist")
        check("and do", lib.custom[0].ids.count == 5 && lib.entries.count == 5, "\(lib.custom[0].ids.count)")
        lib.choose("all"); pump(0.3)

        lib.selectTracks(ids(0..<500)); pump()
        let clock = ContinuousClock(), took = clock.measure { _ = menu(3) }
        let many = menu(3)
        check("500 tracks", titles(many).first == "Analyze 500 tracks" && titles(many)[1] == "Analyze key for 500 tracks" && titles(many)[2] == "Send 500 tracks to review" && titles(many).contains("Edit metadata for 500 tracks…") && titles(many).count == 17, "\(took), \(titles(many))")
        let all = { lib.selectAllTracks(); return clock.measure { _ = menu(3) } }()
        print("     every track:", lib.selectedTracks.count, all)

        #if OPEN
        lib.selectTracks(ids(2...4)); pump()
        let songs = ids(0..<30).map { lib.tracks[$0]! }
        func result(_ song: Song) -> AnalysisResult {
            var next = song
            next.hot["C"] = (song.hot["C"] ?? 0) + 240 / max(60, song.bpm) * 16
            return AnalysisResult(original: song, proposed: next, profile: "ZK", model: .demucs, date: Date(), notes: [])
        }
        work.results = [result(songs[2]), result(songs[3])]; pump()
        print("     mixed:", titles(menu(3)).joined(separator: " | "))
        check("waiting results come first", titles(menu(3)).prefix(3) == ["Use new cues for 2 tracks", "Discard new cues for 2 tracks", "Analyze 1 track"])
        picture(menu(3), "results")
        work.current = songs[4].id; work.waiting = Array(songs[10..<20].map(\.id)); work.progress = 0.42; work.finished = 2; work.total = 13; pump(0.3)
        lib.select(lib.entries[4]); pump()
        check("a running track can be canceled", titles(menu(4)).contains("Cancel analysis of 11 tracks") && !titles(menu(4)).contains("Analyze track"), "\(titles(menu(4)))")
        write(host, "running")
        window.setContentSize(NSSize(width: 1120, height: 830)); pump(0.5); write(host, "running-narrow")
        window.setContentSize(size)
        work.current = nil; work.waiting = []; pump(0.5); write(host, "ready")
        work.results = []; work.failed = [songs[1].id: "The file is missing."]; pump(0.5); write(host, "failed")
        work.failed = [:]
        #endif

        func mouse(_ type: NSEvent.EventType, _ p: NSPoint) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
        }
        var shown = [String]()
        TrackMenu.show = { made, _, _, _ in shown = titles(made) }
        func areas(_ view: NSView) -> [NSView] { (view is DeckTrackMenu.Target.Area ? [view] : []) + view.subviews.flatMap(areas) }
        let title = areas(host).map { $0.convert($0.bounds, to: nil) }.min { $0.minX < $1.minX } ?? .zero, header = NSPoint(x: title.midX, y: title.midY)
        app.sendEvent(mouse(.rightMouseDown, header))
        check("right-click on a deck header opens it", shown.contains("Show in list"), "\(shown)")
        shown = []
        app.sendEvent(mouse(.leftMouseDown, header))
        app.sendEvent(mouse(.leftMouseUp, header))
        app.sendEvent(mouse(.rightMouseDown, NSPoint(x: header.x, y: title.minY - 150)))
        check("a plain click and the pads do not", shown.isEmpty, "\(shown)")
        check("the deck menu", titles(TrackMenu(lib: lib, song: song, ids: [id], deck: 2).build()).prefix(4) == ["Load on deck 1", "Instant double on deck 1", "Preview", "Show in list"],
              titles(TrackMenu(lib: lib, song: song, ids: [id], deck: 2).build()).joined(separator: " | "))
        shown = []
        lib.select(lib.entries[9]); pump()
        check("the keyboard opens the menu of the selected row", TrackMenu.open(in: window) && shown.contains("Load on deck 1"), "\(shown.prefix(2))")
        shown = []
        (rows.accessibilityChildren()?.first as? BrowserCell)?.choose?()
        check("VoiceOver opens the row menu", shown.contains("Load on deck 1"))
        print(failures == 0 ? "all passed" : "\(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}

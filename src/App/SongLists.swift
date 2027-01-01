import AppKit
import StudioKit
import SwiftUI
import UniformTypeIdentifiers

@_silgen_name("nu_studio_list_save")
private func listSave(_ list: UnsafePointer<UInt8>?, _ length: Int, _ path: UnsafePointer<UInt8>?, _ size: Int) -> Int32

@MainActor enum SongLists {
    static let recent = "studio.recentLists", format = "studio.listFormat"
    static let kept = 3, hidden = "200001"
    static var ask: (String, String?) -> URL? = SaveListPanel.run

    static func icon(_ shelf: Shelf) -> String {
        return shelf.kind == 1 ? "folder" : shelf.kind == 4 ? "gearshape" : "music.note.list"
    }

    private static func walk(_ lib: Library, _ visit: (Shelf, Shelf?) -> Void) {
        let nested = Dictionary(grouping: lib.lists.filter { $0.id != hidden }, by: \.parent)
        func inside(_ parent: String, _ folder: Shelf?, _ depth: Int) {
            for shelf in nested[parent] ?? [] where !shelf.name.allSatisfy(\.isWhitespace) {
                visit(shelf, folder)
                if shelf.kind == 1, depth < 12 { inside(shelf.id, shelf, depth + 1) }
            }
        }
        inside("root", nil, 0)
    }

    struct Home: Identifiable, Equatable {
        let shelf: Shelf
        var folder: String?
        var id: String { shelf.id }
    }

    private struct Places {
        let custom, shelved: [Shelf], cut: Int
        var all = [Home](), marks = [[Int]]()
    }
    private static var places: Places?
    private static func placed(_ lib: Library) -> Places {
        if let places, places.cut == lib.cut.songs.count, places.custom == lib.custom, places.shelved == lib.shelved { return places }
        var next = Places(custom: lib.custom, shelved: lib.shelved, cut: lib.cut.songs.count), smart = [Home]()
        walk(lib) { shelf, folder in
            guard shelf.kind != 1 else { return }
            let home = Home(shelf: shelf, folder: folder?.name)
            if shelf.kind == 4 { smart.append(home) } else { next.all.append(home) }
        }
        next.all += smart
        next.marks = next.all.map { $0.shelf.ids.map(\.hashValue) }
        places = next
        return next
    }

    static func homes(_ id: String, _ lib: Library) -> [Home] {
        let places = placed(lib), mark = id.hashValue
        let all = places.all.indices.filter { places.marks[$0].contains(mark) }.map { places.all[$0] }, names = Dictionary(grouping: all, by: \.shelf.name)
        return all.map { home in names[home.shelf.name]!.count > 1 ? home : Home(shelf: home.shelf) }
    }

    static func jump(to shelf: Shelf, _ id: String, _ lib: Library) {
        let all = Dictionary(lib.lists.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var parent = shelf.parent, left = 12
        while let folder = all[parent], left > 0 {
            lib.opened.insert(folder.id)
            (parent, left) = (folder.parent, left - 1)
        }
        lib.choose(shelf.id)
        lib.selected = id
    }

    static func menu(_ ids: [String], _ lib: Library) -> [NSMenuItem] {
        let wanted = Set(ids)
        func item(_ shelf: Shelf) -> NSMenuItem {
            let here = wanted.count == 1 ? shelf.ids.contains(ids[0]) ? 1 : 0 : wanted.intersection(shelf.ids).count
            let item = BrowserMenuItem(shelf.name, checked: here == wanted.count, enabled: here < wanted.count) {
                MainActor.assumeIsolated {
                    lib.add(ids, to: shelf.id)
                    note(shelf.id)
                }
            }
            if here > 0, here < wanted.count { item.state = .mixed }
            return item
        }
        var known = [String: Shelf]()
        let top = tree(lib) { known[$0.id] = $0; return item($0) }
        let last = known.count > 8 ? (UserDefaults.standard.stringArray(forKey: recent) ?? []).compactMap { known[$0] } : []
        var items = [NSMenuItem]()
        if !last.isEmpty { items += [.sectionHeader(title: "Recent")] + last.map(item) + [.sectionHeader(title: "All playlists")] }
        items += top
        if !top.isEmpty { items.append(.separator()) }
        return items + [BrowserMenuItem("New playlist…") {
            MainActor.assumeIsolated {
                PlaylistDraft.ids = ids
                lib.panel = .create
            }
        }]
    }

    static func tree(_ lib: Library, rules: Bool = false, whole: ((Shelf) -> NSMenuItem)? = nil, _ item: (Shelf) -> NSMenuItem) -> [NSMenuItem] {
        var folders = [String: NSMenu](), top = [NSMenuItem]()
        walk(lib) { shelf, folder in
            guard rules || shelf.kind != 4, !shelf.unavailable else { return }
            let next: NSMenuItem
            if shelf.kind == 1 {
                next = NSMenuItem(title: shelf.name, action: nil, keyEquivalent: "")
                next.submenu = NSMenu()
                folders[shelf.id] = next.submenu
            } else { next = item(shelf) }
            if let folder { folders[folder.id]?.addItem(next) } else { top.append(next) }
        }
        func filled(_ item: NSMenuItem) -> Bool {
            guard let list = item.submenu else { return true }
            for inner in list.items where !filled(inner) { list.removeItem(inner) }
            return !list.items.isEmpty
        }
        top = top.filter(filled)
        if let whole {
            walk(lib) { shelf, _ in
                guard let list = folders[shelf.id], !list.items.isEmpty else { return }
                list.insertItem(whole(shelf), at: 0)
                list.insertItem(.separator(), at: 1)
            }
        }
        return top
    }

    static func note(_ id: String) {
        let old = UserDefaults.standard.stringArray(forKey: recent) ?? []
        UserDefaults.standard.set(Array(([id] + old.filter { $0 != id }).prefix(kept)), forKey: recent)
    }

    static func savable(_ lib: Library) -> Bool { lib.shelf.map { $0.kind != 1 && !$0.ids.isEmpty } ?? false }

    private struct Line: Encodable {
        let path, title, artist, album, genre, key: String
        let seconds, bpm: Double
        let rating: Int
        init(_ song: Song) {
            (path, title, artist, album, genre, key) = (song.path, song.title, song.artist, song.album, song.genre, song.key)
            (seconds, bpm, rating) = (song.duration, song.tempo, song.rating)
        }
    }
    private struct List: Encodable { let name: String, songs: [Line] }

    static func save(_ shelf: Shelf, _ lib: Library, as format: String? = nil) {
        guard let file = ask(shelf.shown, format) else { return }
        let songs = shelf.ids.compactMap { lib.tracks[$0].map(Line.init) }
        guard !songs.isEmpty, let list = try? JSONEncoder().encode(List(name: shelf.shown, songs: songs)) else {
            return lib.message = "The playlist could not be saved. Check the tracks in the playlist."
        }
        var path = file.path
        let error = list.withUnsafeBytes { list in
            path.withUTF8 { listSave(list.bindMemory(to: UInt8.self).baseAddress, list.count, $0.baseAddress, $0.count) }
        }
        if error == 0 {
            let skipped = shelf.ids.count - songs.count
            lib.hint("“\(shelf.shown)” saved with \(trackCount(songs.count))." + (skipped > 0 ? " \(skipped) unavailable." : ""))
        }
        else { lib.message = "The playlist could not be saved. " + String(cString: strerror(error)) + "." }
    }
}

@MainActor private final class SaveListPanel: NSObject, NSOpenSavePanelDelegate {
    private static let types: [(String, UTType, String)] = [
        ("m3u8", UTType(filenameExtension: "m3u8") ?? .m3uPlaylist, "M3U8 · for music apps"),
        ("csv", .commaSeparatedText, "CSV · for spreadsheets"),
        ("txt", .plainText, "Text · artist and title")
    ]

    static func run(_ name: String, _ format: String?) -> URL? {
        let panel = NSSavePanel(), names = SaveListPanel()
        let preferred = format ?? UserDefaults.standard.string(forKey: SongLists.format)
        let choice = types.first { $0.0 == preferred } ?? types[0]
        panel.title = "Save playlist"
        panel.delegate = names
        panel.allowedContentTypes = format == nil ? types.map { $0.1 } : [choice.1]
        if #available(macOS 15, *) {
            panel.showsContentTypes = format == nil
            panel.currentContentType = choice.1
        }
        panel.nameFieldStringValue = name.replacingOccurrences(of: "/", with: "-") + "." + choice.0
        guard withExtendedLifetime(names, { panel.runModal() }) == .OK, let file = panel.url else { return nil }
        UserDefaults.standard.set(file.pathExtension.lowercased(), forKey: SongLists.format)
        return file
    }

    func panel(_ sender: Any, displayNameFor type: UTType) -> String? {
        Self.types.first { $0.1 == type }?.2
    }
}

struct SaveListButton: View {
    let lib: Library, shelf: Shelf
    var body: some View {
        Menu("Export to") {
            Button("M3U8…") { SongLists.save(shelf, lib, as: "m3u8") }
            Button("CSV…") { SongLists.save(shelf, lib, as: "csv") }
            Button("Text…") { SongLists.save(shelf, lib, as: "txt") }
        }.disabled(shelf.ids.isEmpty || shelf.unavailable)
    }
}

struct SongListsLine: View {
    @ObservedObject var lib: Library
    let song: Song
    @State private var all = false
    @State private var spot = MenuSpot()
    private static let short = 3

    var body: some View {
        let homes = SongLists.homes(song.id, lib), left = all || homes.count <= Self.short + 1 ? 0 : homes.count - Self.short
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: "music.note.list").font(Theme.text(12)).foregroundStyle(Theme.tertiary).frame(height: 20).accessibilityHidden(true)
            if homes.isEmpty { Text("Not in a playlist").foregroundStyle(Theme.tertiary).frame(height: 20) }
            else {
                TagFlow(gap: 9) {
                    ForEach(homes.dropLast(left)) { home in
                        SongListLink(home: home, here: lib.folder == home.id) { SongLists.jump(to: home.shelf, song.id, lib) }
                    }
                    if left > 0 {
                        Button { all = true } label: { Text("+\(left)").monospacedDigit().foregroundStyle(Theme.tertiary).frame(minWidth: 20, minHeight: 20, alignment: .leading).contentShape(Rectangle()) }
                            .accessibilityLabel("Show \(left) more")
                    }
                }
            }
            Spacer(minLength: 0)
            Button { spot.open(SongLists.menu([song.id], lib)) } label: {
                Image(systemName: "plus").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary).frame(width: 24, height: 20, alignment: .trailing).contentShape(Rectangle())
            }.background(MenuSpot.Area(spot: spot)).help("Add to playlist").accessibilityLabel("Add to playlist")
        }
        .font(Theme.text(12.5))
        .accessibilityElement(children: .contain).accessibilityLabel("Playlists")
        .onChange(of: song.id) { all = false }
    }
}

private struct SongListLink: View {
    let home: SongLists.Home, here: Bool
    let go: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: go) {
            HStack(spacing: 5) {
                Text(home.shelf.name).underline(!here, color: Theme.tertiary).foregroundStyle(here || hover ? Theme.ink : Theme.secondary)
                if let folder = home.folder { Text(folder).foregroundStyle(Theme.tertiary) }
            }.lineLimit(1).frame(height: 20).contentShape(Rectangle())
        }
        .onHover { hover = $0 }
        .accessibilityLabel("Go to " + home.shelf.name + (home.folder.map { " in " + $0 } ?? "")).accessibilityAddTraits(here ? .isSelected : [])
    }
}

@MainActor final class MenuSpot {
    fileprivate weak var view: NSView?

    func open(_ items: [NSMenuItem]) {
        guard let view else { return }
        let menu = NSMenu()
        items.forEach(menu.addItem)
        TrackMenu.show(menu, nil, NSPoint(x: 0, y: view.isFlipped ? view.bounds.maxY + 4 : -4), view)
    }

    struct Area: NSViewRepresentable {
        let spot: MenuSpot
        func makeNSView(context: Context) -> NSView {
            let view = NSView()
            spot.view = view
            return view
        }
        func updateNSView(_ view: NSView, context: Context) { spot.view = view }
    }
}

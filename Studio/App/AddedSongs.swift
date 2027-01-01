import SwiftUI
import StudioKit
import UniformTypeIdentifiers

enum AddTarget: Equatable { case collection, list(String, Int?), folder(String), tags, deck(Int) }

enum SongDrop: Transferable {
    case file(URL), song(String)

    static var transferRepresentation: some TransferRepresentation {
        ProxyRepresentation(importing: { (url: URL) in SongDrop.file(url) })
        ProxyRepresentation(importing: { (text: String) in SongDrop.song(text) })
    }
    static func files(_ items: [SongDrop]) -> [URL] { items.compactMap { if case .file(let url) = $0, url.isFileURL { url } else { nil } } }
    static func songs(_ items: [SongDrop]) -> [String] { items.compactMap { if case .song(let text) = $0 { text } else { nil } } }
}

enum AddedSongs {
    @MainActor static func findKeys(_ ids: [String], in lib: Library) { Analyses.shared.keys.fill(ids, in: lib, added: true) }

    static let types = [UTType.audio, .folder] + ["m3u", "m3u8", "pls"].compactMap { UTType(filenameExtension: $0) }
    @MainActor static var choose: (NSOpenPanel) -> [URL] = { $0.runModal() == .OK ? $0.urls : [] }
    @MainActor static var question: AddedQuestion?
    @MainActor static var reading = 0

    static func files(_ board: NSPasteboard) -> [URL] {
        board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    @MainActor static var dragged: () -> [URL] = { files(NSPasteboard(name: .drag)) }
    @MainActor static func ordered(_ files: [URL]) -> [URL] {
        guard files.count > 1 else { return files }
        let place = Dictionary(dragged().enumerated().map { ($1.standardizedFileURL.path, $0) }, uniquingKeysWith: min)
        let spots = files.compactMap { place[$0.standardizedFileURL.path] }
        guard spots.count == files.count else { return files }
        return zip(spots, files).sorted { $0.0 < $1.0 }.map(\.1)
    }

    static func refusal(_ list: [AddedFind.Refused]) -> String? {
        guard let first = list.first else { return nil }
        guard list.count > 1 else {
            return "“\(first.name)” " + (first.why == "kind" ? "is not music NU CRATE can play." : first.why == "missing" ? "was not found." : "cannot be read.")
        }
        let named = list.prefix(2).map { "“\($0.name)”" }.joined(separator: ", ")
        return "\(list.count.formatted()) files cannot be added: \(named)" + (list.count > 2 ? " and \((list.count - 2).formatted()) more." : ".")
    }
}

struct AddedQuestion {
    let find: AddedFind, target: AddTarget
    let like: [Int], here: [Int: String]
    var better: Bool { like.allSatisfy { AddedTwins.better("." + find.items[$0].kind, "." + find.items[$0].theirs) } }
}

extension Library {
    var addTarget: AddTarget? { addTarget(nil) }

    func addTarget(_ row: Int?) -> AddTarget? {
        guard !paged else { return nil }
        if folder == TagStore.folder { return .tags }
        guard let shelf else { return .collection }
        guard shelf.kind == 0, !shelf.unavailable else { return nil }
        guard let row, sort == "Order", !reversed, query.isEmpty, playFilter == "All", playingOrder.preview == nil else { return .list(shelf.id, nil) }
        return .list(shelf.id, entries.indices.contains(row) ? entries[row].position : shelf.ids.count)
    }

    private func refusal(_ target: AddTarget) -> String? {
        switch target {
        case .list(let id, _):
            guard let shelf = lists.first(where: { $0.id == id }) else { return "This playlist is gone." }
            return shelf.kind == 4 ? "Its rules decide what is in this playlist." : nil
        case .deck(let n):
            return units[n - 1].playing && UserDefaults.standard.bool(forKey: LoadLock.key) ? "Pause deck \(n) before loading a track." : nil
        default: return nil
        }
    }

    func chooseSongs(_ target: AddTarget? = nil) {
        guard panel == nil else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = AddedSongs.types
        (panel.canChooseDirectories, panel.allowsMultipleSelection) = (true, true)
        (panel.prompt, panel.message) = ("Add", "Choose tracks, folders or M3U playlists.")
        addFiles(AddedSongs.choose(panel), to: target ?? addTarget ?? .collection)
    }

    @discardableResult func addFiles(_ urls: [URL], to target: AddTarget) -> Bool {
        let files = urls.filter(\.isFileURL).map(\.path)
        guard !files.isEmpty, panel == nil else { return false }
        if let reason = refusal(target) {
            hint(reason)
            return false
        }
        let songs = tracks.values.map { [$0.id, $0.path, $0.title, $0.artist, $0.duration] as [Any] } + aside.values.map { [$0.id, $0.path, $0.title, $0.artist, $0.duration] as [Any] }
        nonisolated(unsafe) let known = songs
        AddedSongs.reading += 1
        let turn = AddedSongs.reading
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            if AddedSongs.reading == turn { self?.hint(files.count == 1 ? "Reading the file" : "Reading \(files.count.formatted()) files") }
        }
        Task {
            let find = await Task.detached(priority: .userInitiated) { AddedFind(files, beside: known) }.value
            if AddedSongs.reading == turn { AddedSongs.reading += 1 }
            while panel != nil { try? await Task.sleep(for: .milliseconds(200)) }
            guard var find else { return hint("These files could not be read.") }
            var like = find.items.indices.filter { find.items[$0].state == "like" }
            nonisolated(unsafe) let there = Array(tracks.values) + Array(aside.values)
            let found = find, (here, same, worse) = await Task.detached(priority: .userInitiated) { found.twins(there) }.value
            for (at, song) in worse { find.ask(at, beside: song) }
            like = (like.filter { here[$0] == nil && !same.contains($0) } + worse.keys).sorted()
            guard !like.isEmpty else { return add(find, to: target, here: here) }
            if case .deck = target, find.items.count == 1 {
                add(find, to: target)
                return hint("This track was already here as \(find.items[0].theirs). Loaded the one in your library.")
            }
            AddedSongs.question = AddedQuestion(find: find, target: target, like: like, here: here)
            message = ""
            panel = .added
        }
        return true
    }

    func add(_ find: AddedFind, to target: AddTarget, twice: Set<Int> = [], here: [Int: String] = [:]) {
        var ids = [String?](repeating: nil, count: find.items.count), fresh = [Int]()
        for (at, id) in here { ids[at] = id }
        for (at, item) in find.items.enumerated() where ids[at] == nil && item.state == "new" || twice.contains(at) {
            ids[at] = item.song?.id
            fresh.append(at)
        }
        for (at, item) in find.items.enumerated() where ids[at] == nil { ids[at] = item.id ?? item.of.flatMap { ids[$0] } }
        var seen = Set<String>()
        let all = ids.compactMap { $0 }.filter { seen.insert($0).inserted }
        let hidden = all.filter { cut.songs.contains($0) }
        if !hidden.isEmpty { removals.act(["do": "back", "ids": hidden]) }

        var shelves = [Shelf](), puts = [[String: Any]](), own = [[String: Any]](), lists = custom, into: String?, count = 0
        var join: (Shelf, [String], Int, Int)?
        func made(_ parent: String) {
            for group in find.groups where parent != "" || group.list {
                var once = Set<String>()
                let tracks = group.items.compactMap { ids[$0] }.filter { once.insert($0).inserted }
                shelves.append(Shelf(id: UUID().uuidString, name: group.name, parent: parent == "" ? "root" : parent, order: 0, kind: 0, ids: tracks, unavailable: false))
            }
        }
        switch target {
        case .collection, .deck: made("")
        case .folder(let parent): made(parent)
        case .tags: break
        case .list(let id, let place):
            into = id
            if let at = lists.firstIndex(where: { $0.id == id }) {
                let present = Set(lists[at].ids), new = all.filter { !present.contains($0) }
                count = new.count
                if !new.isEmpty {
                    lists[at].ids.insert(contentsOf: new, at: min(place ?? .max, lists[at].ids.count))
                    own.append(["list": id, "tracks": new])
                }
            } else if let list = whole.lists.first(where: { $0.id == id }) {
                let shown = cut.shown(list), present = Set(shown.map { list.ids[$0] }), new = all.filter { !present.contains($0) }
                count = new.count
                let at = place.flatMap { shown.indices.contains($0) ? shown[$0] : nil } ?? list.ids.count
                if !new.isEmpty {
                    puts.append(["list": id, "ids": list.ids, "at": at, "tracks": new])
                    join = (list, new, at, min(place ?? .max, shown.count))
                }
            }
        }
        for shelf in shelves { own.append(["list": shelf.id, "tracks": shelf.ids]) }
        lists = shelves + lists

        var step: UInt64?
        if !fresh.isEmpty || !puts.isEmpty || !own.isEmpty {
            do {
                step = try added.ask(["do": "drop", "songs": fresh.map { find.fresh($0).merging(["twice": twice.contains($0)]) { a, _ in a } }, "puts": puts, "own": own, "made": shelves.map(\.id)]) as UInt64
                if let (list, tracks, at, row) = join { joinOrder(list, tracks, at: at, row: row) }
            } catch { return message = error.localizedDescription }
        }
        var fills = [String: [Song]]()
        for at in here.keys.sorted() {
            if let id = here[at], let song = find.song(at) { fills[id, default: []].append(song) }
        }
        let saved = finishAdded(step, fills)
        if !fresh.isEmpty || !puts.isEmpty || !hidden.isEmpty { relayer() }
        if !own.isEmpty { persist(lists) }
        if target == .tags { addTags(all) }
        if let shelf = shelves.first, case .folder(let parent) = target { opened.insert(parent); choose(shelf.id) }
        show(all)
        if case .deck(let n) = target, let first = ids.first ?? nil { load(first, to: n) }
        if saved { hint(told(find, all, fresh.count, shelves, into, count, target)) }
        AddedScans.shared.start(self)
        if !fresh.isEmpty { LibraryRefresh.shared?.join() }
    }

    private func told(_ find: AddedFind, _ all: [String], _ fresh: Int, _ shelves: [Shelf], _ into: String?, _ count: Int, _ target: AddTarget) -> String {
        let refused = AddedSongs.refusal(find.refused), old = all.count - fresh
        var words = [String]()
        if all.isEmpty {
            return refused ?? "There is no music in \(find.groups.isEmpty ? "these files" : "this folder")."
        } else if let into, let name = lists.first(where: { $0.id == into })?.name {
            words.append(count == 0 ? (all.count == 1 ? "This track is" : "These tracks are") + " already in “\(name)”." : "\(trackCount(count)) added to “\(name)”. ⌘Z undoes it.")
        } else if !shelves.isEmpty {
            let named = shelves.count == 1 ? "“\(shelves[0].name)”" : "\(shelves.count.formatted()) new playlists"
            words.append("\(trackCount(all.count)) added to \(named). ⌘Z undoes it.")
        } else if fresh == 0 {
            words.append((old == 1 ? "This track is" : "These tracks are") + " already in the collection.")
        } else {
            words.append("\(trackCount(fresh)) added. ⌘Z undoes it.")
            if old > 0 { words.append(old == 1 ? "1 was already here." : "\(old.formatted()) were already here.") }
        }
        if let refused { words.append(refused) }
        return words.joined(separator: " ")
    }

    private func show(_ ids: [String]) {
        guard !ids.isEmpty, folder != TagStore.folder || ids.contains(where: tagged.contains) else { return }
        if folder == "all", !ids.contains(where: rows.contains) { (query, playFilter) = ("", "All"); rebuild() }
        selectTracks(ids)
    }

    func relayer(new rows: [AddedRow] = [], still: Bool = false) {
        var next = LibraryUpdate(self)
        next.place(added.layer(plain, removals, fresh: false), new: rows)
        next.place(removals.place(next.whole, fresh: false))
        if still {
            next.changed = Set(rows.map(\.song.id))
            next.live = next.changed
        }
        adopt(next, own: RemovalShift(folder: ""), still: still)
        if let note = added.note { message = note }
    }

    func settleScan(_ rows: [AddedRow]) {
        let layer = added.layer(plain, removals, fresh: false)
        var draft = LibraryUpdate(self)
        draft.place(layer, new: rows)
        let changes = rows.compactMap { row -> Revision? in
            guard let now = draft.tracks[row.song.id] ?? draft.aside[row.song.id], now != row.song,
                  let last = history.last(where: { $0.original.id == row.song.id }) else { return nil }
            return Revision(date: Date(), action: last.action, original: row.song, proposed: now)
        }
        if !changes.isEmpty {
            do { try journal.append(changes, after: history) } catch { return message = "Could not save this edit. " + error.localizedDescription }
            history += changes
        }
        relayer(new: rows, still: true)
    }

    func undoAdded(_ step: UInt64?, _ fills: [Revision] = []) -> Bool {
        var request: [String: Any] = ["do": "step", "own": custom.map(\.id), "hidden": Array(cut.songs)]
        request["step"] = step
        guard let found: AddedStore.Step = try? added.ask(request) else { return undoFills(fills) }
        guard !playing(found.songs) else {
            pushAdded(found.id, fills)
            return true
        }
        (request["do"], request["step"]) = ("undo", found.id)
        let back: AddedStore.Back, was = active
        do { back = try added.ask(request) } catch {
            if !fills.isEmpty { pushAdded(found.id, fills) }
            message = error.localizedDescription
            return true
        }
        guard back.done else { return undoFills(fills) }
        let gone = Set(back.songs ?? []), made = Set(back.made ?? [])
        for deck in units where gone.contains(deck.id) { eject(deck.number) }
        active = was
        var lists = custom, left = 0, name: String?
        for own in back.own ?? [] {
            guard let at = lists.firstIndex(where: { $0.id == own.list }) else { continue }
            name = lists[at].name
            for id in own.tracks { if let spot = lists[at].ids.lastIndex(of: id) { lists[at].ids.remove(at: spot); left += 1 } }
        }
        for at in lists.indices where lists[at].ids.contains(where: gone.contains) { lists[at].ids.removeAll(where: gone.contains) }
        lists.removeAll { made.contains($0.id) && $0.ids.isEmpty }
        if made.contains(folder), !lists.contains(where: { $0.id == folder }) { choose("all") }
        if lists != custom { persist(lists) }
        relayer()
        Arrivals.shared.takeBack(found.id, back.songs ?? [])
        for (id, tracks) in back.lists ?? [:] { (name, left) = (whole.lists.first { $0.id == id }?.name, left + tracks.count) }
        if gone.isEmpty, let name { hint("\(trackCount(left)) out of “\(name)” again.") } else { hint("\(trackCount(gone.count)) out of the collection again.") }
        _ = undoFills(fills)
        return true
    }

    func undoSaved() -> Bool {
        let mine: AddedStore.Step? = try? added.ask(["do": "step", "own": custom.map(\.id), "hidden": Array(cut.songs)])
        let removal: UInt64 = (try? removals.ask(["do": "last", "own": custom.map(\.id)])) ?? 0, tags = mytags.last
        let order: UInt64 = (try? removals.orders.ask(["do": "last", "own": custom.map(\.id)])) ?? 0
        if order > 0, order >= removal, order >= tags / 1000, order >= mine?.id ?? 0 { return undoOrder(nil) }
        if let mine, mine.id > removal, mine.id >= tags / 1000 { return undoAdded(mine.id) }
        return tags > 0 && tags / 1000 >= removal ? undoMyTags(nil) : undoRemoval(nil)
    }

    func putSongs(_ ids: [String], in shelf: String, at place: Int? = nil) {
        guard let list = whole.lists.first(where: { $0.id == shelf }), list.kind == 0, !list.unavailable else { return }
        let shown = cut.shown(list), present = Set(shown.map { list.ids[$0] }), new = ids.filter { !present.contains($0) && tracks[$0] != nil }
        guard !new.isEmpty else { return hint((ids.count == 1 ? "This track is" : "These tracks are") + " already in “\(list.name)”.") }
        let at = place.flatMap { shown.indices.contains($0) ? shown[$0] : nil } ?? list.ids.count
        do {
            let step: UInt64 = try added.ask(["do": "drop", "puts": [["list": shelf, "ids": list.ids, "at": at, "tracks": new] as [String: Any]]])
            pushAdded(step)
            joinOrder(list, new, at: at, row: min(place ?? .max, shown.count))
        } catch { return message = error.localizedDescription }
        relayer(still: folder != shelf)
        hint("\(trackCount(new.count)) added to “\(list.name)”. ⌘Z undoes it.")
    }

    func take(_ items: [SongDrop], on shelf: String) -> Bool {
        let files = SongDrop.files(items)
        guard files.isEmpty else {
            let folder = smart.shelves[shelf]?.kind == 1 || shelf == "root"
            return addFiles(AddedSongs.ordered(files), to: shelf == "all" ? .collection : shelf == TagStore.folder ? .tags : folder ? .folder(shelf) : .list(shelf, nil))
        }
        return drop(SongDrop.songs(items), on: shelf)
    }
}

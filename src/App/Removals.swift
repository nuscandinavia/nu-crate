import AppKit
import StudioKit

@_silgen_name("nu_studio_removal_open")
private func removalOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ saves: Bool) -> OpaquePointer
@_silgen_name("nu_studio_removal_ask")
private func removalAsk(_ all: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_studio_removal_plan")
private func removalPlan(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_studio_removal_close")
private func removalClose(_ all: OpaquePointer)

struct RemovalCut: Decodable, Equatable, Sendable {
    private enum CodingKeys: CodingKey { case songs, spots }
    var songs = Set<String>(), spots = [String: Set<Int>](), orders = [String: [Int]]()
    var isEmpty: Bool { songs.isEmpty && spots.isEmpty && orders.isEmpty }
    var lists: Set<String> { Set(spots.keys).union(orders.keys) }
    func hides(_ shelf: Shelf) -> Bool { spots[shelf.id] != nil || orders[shelf.id] != nil || !songs.isEmpty && shelf.ids.contains(where: songs.contains) }
    func shown(_ shelf: Shelf) -> [Int] {
        let spots = spots[shelf.id] ?? []
        let all = orders[shelf.id].flatMap { $0.count == shelf.ids.count ? $0 : nil } ?? Array(shelf.ids.indices)
        return all.filter { !spots.contains($0) && !songs.contains(shelf.ids[$0]) }
    }
    func trimmed(_ shelf: Shelf) -> Shelf {
        guard hides(shelf) else { return shelf }
        var next = shelf
        next.ids = shown(shelf).map { shelf.ids[$0] }
        return next
    }
}

struct RemovalPlan: @unchecked Sendable {
    struct Stays: Decodable, Equatable { let shared, missing, locked, volume: Int }
    private struct Counts: Decodable { let files, folders: Int, stays: Stays }
    let files, folders: Int, stays: Stays, raw: Any

    init?(_ found: Data) {
        guard let counts = try? JSONDecoder().decode(Counts.self, from: found),
              let raw = (try? JSONSerialization.jsonObject(with: found) as? [String: Any])?["plan"] else { return nil }
        (files, folders, stays, self.raw) = (counts.files, counts.folders, counts.stays, raw)
    }
}

struct RemovalRequest: Codable, Sendable {
    struct Song: Codable { let id, uuid: String }
    struct List: Codable { let id: String, was: [String], drop: [Int] }
    let version: Int, songs: [Song], lists: [List]
    var data: Data? { try? JSONEncoder().encode(self) }
}

final class Removals: @unchecked Sendable {
    struct End: Decodable { let files, folders, kept: Int }
    struct Back: Decodable {
        struct Own: Decodable { let list: String, items: [Item] }
        struct Item: Decodable {
            let at: Int, track: String
            init(from decoder: Decoder) throws {
                var values = try decoder.unkeyedContainer()
                (at, track) = (try values.decode(Int.self), try values.decode(String.self))
            }
        }
        let done: Bool, songs: [String]?, spots: [String: [Int]]?, own: Own?, files, lost, taken, refused: Int?
    }
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String? }
    private struct State: Decodable { let songs, lists: [String], kept: [String]?, note: String? }
    private struct Next: Decodable { let path: String?, folder: Bool?, end: End? }

    static let songsRow = "removed tracks", listsRow = "changed playlists"
    nonisolated(unsafe) static var home = FileManager.default.homeDirectoryForCurrentUser
    nonisolated(unsafe) static var trash: (URL) -> URL? = { file in
        var place: NSURL?
        return (try? FileManager.default.trashItem(at: file, resultingItemURL: &place)).flatMap { place as URL? }
    }
    nonisolated(unsafe) static var trashable: (URL) -> Bool = { file in
        if (try? FileManager.default.url(for: .trashDirectory, in: .userDomainMask, appropriateFor: file, create: false)) != nil { return true }
        let disk = try? file.resourceValues(forKeys: [.volumeIsLocalKey, .volumeIsReadOnlyKey])
        return disk?.volumeIsLocal == true && disk?.volumeIsReadOnly == false
    }
    private let store: OpaquePointer, lock = NSLock(), app: [String]
    let orders: ListOrders
    private(set) var note: String?
    @MainActor var busy = false

    init(_ folder: URL, saves: Bool) {
        var path = folder.path
        orders = ListOrders(folder, saves: saves)
        store = path.withUTF8 { removalOpen($0.baseAddress, $0.count, saves) }
        app = [studioRoot.path, studioRoot.deletingLastPathComponent().path, folder.path, Bundle.main.bundlePath]
    }

    deinit { removalClose(store) }

    private func send<T: Decodable>(_ request: [String: Any]) throws -> T {
        let request = try JSONSerialization.data(withJSONObject: request)
        var size = 0
        let found = request.withUnsafeBytes { removalAsk(store, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        let reply = try JSONDecoder().decode(Reply<T>.self, from: found.map { Data(bytes: $0, count: size) } ?? Data())
        guard let answer = reply.ok else { throw SmartFault(errorDescription: reply.error ?? "The removal could not be saved.") }
        return answer
    }
    func ask<T: Decodable>(_ request: [String: Any]) throws -> T { try lock.withLock { try send(request) } }
    func act(_ request: [String: Any]) {
        struct Nothing: Decodable { init(from decoder: Decoder) {} }
        lock.withLock { _ = try? send(request) as Nothing }
    }

    var hidden: (songs: Set<String>, kept: Set<String>) {
        lock.withLock {
            guard let state: State = try? send(["do": "state"]) else { return ([], []) }
            if let said = state.note { note = said }
            return (Set(state.songs), Set(state.kept ?? []))
        }
    }
    private func known(_ source: LibrarySource, _ state: State) -> [String: Any] {
        let lists = Set(state.lists)
        return ["known": Dictionary(uniqueKeysWithValues: state.songs.compactMap { id in source.places[id].map { (id, source.tracks[$0].uuid) } }),
                "lists": Dictionary(lists.isEmpty ? [] : source.lists.filter { lists.contains($0.id) }.map { ($0.id, $0.ids) }, uniquingKeysWith: { a, _ in a })]
    }
    func place(_ source: LibrarySource, fresh: Bool) -> RemovalCut {
        var next = cuts(source, fresh: fresh)
        next.orders = orders.place(source, fresh: fresh)
        if let said = orders.note { note = said }
        return next
    }
    private func cuts(_ source: LibrarySource, fresh: Bool) -> RemovalCut {
        lock.withLock {
            guard let state: State = try? send(["do": "state"]) else { return RemovalCut() }
            if let said = state.note { note = said }
            guard !state.songs.isEmpty || !state.lists.isEmpty else { return RemovalCut() }
            return (try? send(["do": "place", "fresh": fresh].merging(known(source, state)) { a, _ in a })) ?? RemovalCut()
        }
    }
    func request(_ source: LibrarySource, songs: Bool, cuts: Bool) throws -> RemovalRequest? {
        guard songs || cuts else { return nil }
        return try lock.withLock {
            let state: State = try send(["do": "state"])
            return try send(["do": "plan", "songs": songs, "cuts": cuts].merging(known(source, state)) { a, _ in a })
        }
    }

    private var ground: [String: Any] { ["home": Self.home.path, "app": app] }

    func weigh(_ songs: [String], albums: [String: String], beside others: [String]) -> RemovalPlan? {
        var roots = [String: URL]()
        for song in songs {
            let folder = URL(fileURLWithPath: song).deletingLastPathComponent()
            guard let root = try? folder.resourceValues(forKeys: [.volumeURLKey]).volume, roots[root.path] == nil else { continue }
            roots[root.path] = folder
        }
        var ground = ground
        ground["shut"] = roots.filter { !Self.trashable($0.value) }.map(\.key)
        guard let request = try? JSONSerialization.data(withJSONObject: ["songs": songs, "albums": albums, "others": others, "ground": ground]) else { return nil }
        return request.withUnsafeBytes { bytes in kernelAnswer { removalPlan(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }.flatMap(RemovalPlan.init)
    }

    func empty(_ step: UInt64) -> End? {
        while let next: Next = try? ask(["do": "next", "step": step, "ground": ground]) {
            guard let path = next.path else { return next.end }
            var done: [String: Any] = ["do": "moved", "step": step, "path": path]
            done["to"] = Self.trash(URL(fileURLWithPath: path, isDirectory: next.folder == true))?.path
            act(done)
        }
        return nil
    }
}

struct RemovalShift {
    let folder: String
    var out = [Int](), back = [Int](), turn = [Int]()

    func follow(_ wanted: [BrowserEntry]) -> [BrowserEntry: BrowserEntry] {
        if !turn.isEmpty {
            var place = [Int: Int](), found = [BrowserEntry: BrowserEntry]()
            for (now, was) in turn.enumerated() { place[was] = now }
            for entry in wanted { found[entry] = place[entry.position].map { BrowserEntry(track: entry.track, position: $0) } }
            return found
        }
        return Dictionary(wanted.compactMap { entry in
            guard !out.contains(entry.position) else { return nil }
            var at = entry.position - out.count { $0 < entry.position }
            for place in back.sorted() where place <= at { at += 1 }
            return (entry, BrowserEntry(track: entry.track, position: at))
        }, uniquingKeysWith: { a, _ in a })
    }
}

extension LibrarySource {
    init(_ source: LibrarySource, lists: [Shelf]) {
        (tracks, facts, places, self.lists) = (source.tracks, source.facts, source.places, lists)
    }
}

extension LibraryUpdate {
    @MainActor init(_ lib: Library) {
        (plain, whole, source, original, tracks) = (lib.plain, lib.whole, lib.catalog, lib.original, lib.tracks)
        turn = lib.turn
        (held, edits, cut, aside) = (lib.held, lib.history.count, lib.cut, lib.aside)
    }

    mutating func place(_ next: RemovalCut) {
        defer { cut = next }
        guard next != cut else { return }
        guard next.songs != cut.songs else {
            source = LibrarySource(source, lists: zip(whole.lists, source.lists).map { next.spots[$0.id] == cut.spots[$0.id] && next.orders[$0.id] == cut.orders[$0.id] ? $1 : next.trimmed($0) })
            return
        }
        arrange(next)
    }

    mutating func arrange(_ next: RemovalCut) {
        var kept = [Song](), now = [Song](), gone = [String: Song]()
        kept.reserveCapacity(whole.tracks.count)
        now.reserveCapacity(whole.tracks.count)
        for song in whole.tracks {
            let edited = tracks[song.id] ?? aside[song.id] ?? song
            if next.songs.contains(song.id) { gone[song.id] = edited } else {
                kept.append(song)
                now.append(edited)
            }
        }
        aside = gone
        source = LibrarySource(tracks: kept, lists: whole.lists.map(next.trimmed), facts: whole.facts)
        original = TrackTable(source.places, kept)
        tracks = TrackTable(source.places, now)
    }
}

@MainActor enum RemovalDraft {
    static var ids = [String]()
}

extension Library {
    var picked: [BrowserEntry] { selection.rows.filter { entries.indices.contains($0) }.map { entries[$0] } }

    private func after(_ gone: (BrowserEntry) -> Bool) -> BrowserEntry? {
        guard let last = selection.rows.last(where: { entries.indices.contains($0) && gone(entries[$0]) }) else { return nil }
        return entries[last...].first { !gone($0) } ?? entries[..<last].last { !gone($0) }
    }

    private func counted(_ n: Int, _ rest: String) -> String { "\(trackCount(n)) \(rest)" }

    func removeEntries(_ chosen: [BrowserEntry]? = nil) {
        let chosen = chosen ?? picked
        guard !chosen.isEmpty else { return }
        if folder == TagStore.folder {
            editTags(.remove, chosen.map(\.track))
        } else if let own = custom.first(where: { $0.id == folder }) {
            removeOwn(chosen, from: own)
        } else if let shelf, shelf.kind == 4 {
            hint("Its rules decide what is in this playlist.")
        } else if let shelf, let whole = whole.lists.first(where: { $0.id == shelf.id }) {
            let shown = cut.shown(whole), spots = Set(chosen.map(\.position)).filter(shown.indices.contains).sorted()
            let next = after { spots.contains($0.position) }
            do {
                let step: UInt64 = try removals.ask(["do": "cut", "list": shelf.id, "spots": spots.map { shown[$0] }, "ids": whole.ids])
                pushRemoval(step)
            } catch { message = error.localizedDescription; return }
            if let next { select(next) }
            replace(RemovalShift(folder: shelf.id, out: spots))
            hint(counted(spots.count, "removed from “\(shelf.name)”. ⌘Z undoes it."))
        } else {
            let mark = KeyboardPlans.shared.mark("remove.all")
            hint((mark.isEmpty ? "The track menu" : mark) + " removes tracks from the collection.")
        }
    }

    private func removeOwn(_ chosen: [BrowserEntry], from own: Shelf) {
        let spots = Set(chosen.filter { own.ids.indices.contains($0.position) && own.ids[$0.position] == $0.track }.map(\.position)).sorted()
        guard !spots.isEmpty else { return }
        let next = after { spots.contains($0.position) }, shift = RemovalShift(folder: own.id, out: spots)
        var lists = custom
        guard let at = lists.firstIndex(where: { $0.id == own.id }) else { return }
        for spot in spots.reversed() { lists[at].ids.remove(at: spot) }
        guard persist(lists) else { return }
        if let step: UInt64 = try? removals.ask(["do": "own", "list": own.id, "items": spots.map { [$0, own.ids[$0]] as [Any] }]) { pushRemoval(step) }
        reselect([next].compactMap { $0 }.compactMap { shift.follow([$0])[$0] })
        hint(counted(spots.count, "removed from “\(own.name)”. ⌘Z undoes it."))
    }

    func replace(_ shift: RemovalShift? = nil) {
        var next = LibraryUpdate(self)
        next.place(removals.place(whole, fresh: false))
        adopt(next, own: shift ?? RemovalShift(folder: ""))
        if let note = removals.note { message = note }
    }

    func playing(_ ids: [String]) -> Bool {
        let gone = Set(ids)
        guard let deck = units.first(where: { gone.contains($0.id) && !$0.canUnload }) else { return false }
        hint(ids.count == 1 ? "Deck \(deck.number) is playing this track. Pause it first." : "Deck \(deck.number) is playing one of these tracks. Pause it first.")
        return true
    }

    func askRemoval(_ ids: [String]? = nil) {
        let ids = (ids ?? selectedTracks).filter { tracks[$0] != nil }
        guard panel == nil, !ids.isEmpty, !playing(ids) else { return }
        guard !removals.busy else { hint("Files are still moving to the Trash."); return }
        RemovalDraft.ids = ids
        panel = .remove
    }

    func weighRemoval(_ ids: [String]) async -> RemovalPlan? {
        let gone = Set(ids), songs = ids.compactMap { tracks[$0] }, others = tracks.values.lazy.filter { !gone.contains($0.id) }.map(\.path) as [String], removals = removals
        return await Task.detached(priority: .userInitiated) {
            let albums = Dictionary(songs.filter { !$0.album.isEmpty }.map { ($0.path, $0.album) }, uniquingKeysWith: { first, _ in first })
            return removals.weigh(songs.map(\.path), albums: albums, beside: others)
        }.value
    }

    @discardableResult func removeSongs(_ ids: [String], disk: RemovalPlan? = nil) -> Task<Void, Never>? {
        let songs = ids.compactMap { tracks[$0] }, gone = Set(ids), was = active
        guard !songs.isEmpty, !playing(ids), !removals.busy else { return nil }
        let next = after { gone.contains($0.track) }, step: UInt64
        do {
            var request: [String: Any] = ["do": "songs", "songs": songs.map { ["id": $0.id, "uuid": $0.uuid, "path": $0.path] }]
            request["disk"] = disk?.raw
            step = try removals.ask(request)
        } catch { message = error.localizedDescription; return nil }
        pushRemoval(step)
        for deck in units where gone.contains(deck.id) { eject(deck.number) }
        active = was
        if let next { select(next) }
        replace()
        guard disk != nil else { hint(counted(songs.count, "removed. ⌘Z undoes it.")); return nil }
        removals.busy = true
        hint(counted(songs.count, "removed. Moving files to the Trash."))
        let removals = removals
        return Task {
            let end = await Task.detached(priority: .userInitiated) { removals.empty(step) }.value
            removals.busy = false
            let left = end?.kept ?? 0
            if end == nil || left > 0 { message = left == 1 ? "1 file could not be moved to the Trash. It is still in its folder." : "Some files could not be moved to the Trash. They are still in their folders." }
            else { hint(counted(songs.count, "removed. ⌘Z undoes it.")) }
        }
    }

    func undoRemoval(_ step: UInt64?) -> Bool {
        let back: Removals.Back
        do {
            var request: [String: Any] = ["do": "undo", "own": custom.map(\.id)]
            request["step"] = step
            back = try removals.ask(request)
        } catch { message = error.localizedDescription; return true }
        guard back.done else { return false }
        if let own = back.own { return undoOwn(own) }
        let songs = back.songs ?? [], spots = back.spots ?? [:]
        if let (id, raw) = spots.first, let list = whole.lists.first(where: { $0.id == id }) {
            var next = cut
            let old = next.shown(list)
            next = removals.place(whole, fresh: false)
            let shown = next.shown(list), found = shown.indices.filter { raw.contains(shown[$0]) && !old.contains(shown[$0]) }
            replace(RemovalShift(folder: id, back: found))
            if folder == id { reselect(found.map { BrowserEntry(track: list.ids[shown[$0]], position: $0) }) }
            hint(counted(found.count, "back in “\(list.name)”."))
            return true
        }
        replace()
        selectTracks(songs)
        let kept = (back.lost ?? 0) + (back.taken ?? 0) + (back.refused ?? 0), are = songs.count == 1 ? "is back." : "are back."
        if kept == 0 { hint(counted(songs.count, are)); return true }
        let why = back.lost ?? 0 > 0 ? "no longer in the Trash" : back.taken ?? 0 > 0 ? "still in the Trash because the place is taken" : "still in the Trash. Put it back in Finder"
        message = counted(songs.count, are) + " \(kept == 1 ? "1 file is" : "\(kept.formatted()) files are") \(why)."
        return true
    }

    private func undoOwn(_ own: Removals.Back.Own) -> Bool {
        var lists = custom
        guard let at = lists.firstIndex(where: { $0.id == own.list }) else { return false }
        var found = [BrowserEntry]()
        for item in own.items {
            let place = min(item.at, lists[at].ids.count)
            lists[at].ids.insert(item.track, at: place)
            found.append(BrowserEntry(track: item.track, position: place))
        }
        guard persist(lists) else { return true }
        if folder == own.list { reselect(found) }
        hint(counted(found.count, "back in “\(lists[at].name)”."))
        return true
    }
}

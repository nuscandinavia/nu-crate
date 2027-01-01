import Foundation
import StudioKit

@_silgen_name("nu_studio_added_open")
private func addedOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ saves: Bool) -> OpaquePointer
@_silgen_name("nu_studio_added_ask")
private func addedAsk(_ all: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_studio_added_close")
private func addedClose(_ all: OpaquePointer)
@_silgen_name("nu_studio_added_look")
private func addedLook(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_studio_added_twins")
private func addedTwins(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_studio_added_rewrite")
private func addedRewrite(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ pairs: UnsafePointer<UInt8>?, _ count: Int) -> Int32

struct AddedRow: Decodable, Sendable { let song: Song, facts: TrackFacts? }
struct AddedMove: Decodable, Sendable { let from, was, to, uuid: String, own: Bool, song: Song }

struct AddedFind: @unchecked Sendable {
    struct Item: Decodable { let path: String; var state: String, id: String?; let of: Int?, kind: String; var theirs: String; let song: Named? }
    struct Named: Decodable { let id, title, artist: String }
    struct Group: Decodable { let name: String, list: Bool, items: [Int] }
    struct Refused: Decodable { let name, why: String }
    private struct Typed: Decodable { let items: [Item], groups: [Group], refused: [Refused] }
    private(set) var items: [Item]
    let groups: [Group], refused: [Refused]
    private let raw: [[String: Any]]

    init?(_ files: [String], beside songs: [[Any]]) {
        guard let ask = try? JSONSerialization.data(withJSONObject: ["files": files, "songs": songs]) else { return nil }
        let found = ask.withUnsafeBytes { bytes in kernelAnswer { addedLook(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }
        guard let found, let typed = try? JSONDecoder().decode(Typed.self, from: found),
              let plain = (try? JSONSerialization.jsonObject(with: found) as? [String: Any])?["items"] as? [[String: Any]], plain.count == typed.items.count else { return nil }
        (items, groups, refused, raw) = (typed.items, typed.groups, typed.refused, plain)
    }

    func fresh(_ at: Int) -> [String: Any] { raw[at].filter { ["song", "facts", "extra"].contains($0.key) } }
    func song(_ at: Int) -> Song? {
        raw[at]["song"].flatMap { try? JSONSerialization.data(withJSONObject: $0) }.flatMap { try? JSONDecoder().decode(Song.self, from: $0) }
    }
    mutating func ask(_ at: Int, beside song: Song) {
        (items[at].state, items[at].id, items[at].theirs) = ("like", song.id, AddedTwins.kind(song.path))
    }
    func twins(_ songs: [Song]) -> (here: [Int: String], same: Set<Int>, worse: [Int: Song]) {
        var here = [Int: String](), same = Set<Int>(), worse = [Int: Song]()
        let open = items.indices.filter { ["new", "like"].contains(items[$0].state) }
        guard (1...12).contains(open.count) else { return (here, same, worse) }
        for at in open {
            guard let mine = song(at) else { continue }
            var near = songs.filter { abs($0.duration - mine.duration) < 2 }
            let split = near.partition { AddedTwins.better(items[at].path, $0.path) }
            func twin(_ songs: ArraySlice<Song>) -> String? { AddedTwins.find([AddedTwins.row(mine)], songs.map(AddedTwins.row)).first.flatMap { $0.count == 3 ? $0[1] : nil } }
            if let id = twin(near[..<split]) { here[at] = id }
            else if items[at].state == "new", let id = twin(near[split...]) { worse[at] = near.first { $0.id == id } }
            else if let of = items[at].of, let first = song(of), !AddedTwins.better(items[at].path, items[of].path), !AddedTwins.find([AddedTwins.row(mine)], [AddedTwins.row(first)]).isEmpty { same.insert(at) }
        }
        return (here, same, worse)
    }
}

enum AddedTwins {
    private static let whole: Set<String> = ["aif", "aiff", "aifc", "wav", "wave", "flac"]
    private static func whole(_ path: String) -> Bool { whole.contains((path as NSString).pathExtension.lowercased()) }
    static func better(_ mine: String, _ theirs: String) -> Bool { whole(mine) && !whole(theirs) }
    static func kind(_ path: String) -> String {
        let kind = (path as NSString).pathExtension.uppercased()
        return ["AIF": "AIFF", "AIFC": "AIFF", "WAVE": "WAV"][kind] ?? kind
    }
    static func row(_ song: Song) -> [Any] { [song.id, song.uuid, song.path, song.title, song.duration] }
    static func find(_ mine: [[Any]], _ theirs: [[Any]]) -> [[String]] {
        guard !mine.isEmpty, !theirs.isEmpty, let ask = try? JSONSerialization.data(withJSONObject: ["mine": mine, "theirs": theirs]) else { return [] }
        let found = ask.withUnsafeBytes { bytes in kernelAnswer { addedTwins(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }
        return found.flatMap { try? JSONDecoder().decode([[String]].self, from: $0) } ?? []
    }
}

final class AddedStore: @unchecked Sendable {
    struct Mark: Decodable { let id, uuid, path: String, sent, back: Bool, scan: String, doubt, seconds: Double?, source, title: String?, twice: Bool? }
    struct Back: Decodable {
        struct Own: Decodable { let list: String, tracks: [String] }
        let done: Bool, songs: [String]?, lists: [String: [String]]?, own: [Own]?, made: [String]?
    }
    struct Step: Decodable { let id: UInt64, songs: [String] }
    struct Plan: @unchecked Sendable {
        struct List: Decodable { let id: String, was, now: [String] }
        private struct Counts: Decodable { let lists: [List], left, lost: Int }
        let songs: [String], lists: [List], left, lost: Int, raw: [String: Any]
        init() { (songs, lists, left, lost, raw) = ([], [], 0, 0, [:]) }
        init(_ raw: [String: Any]) throws {
            let counts = try JSONDecoder().decode(Counts.self, from: JSONSerialization.data(withJSONObject: raw))
            (lists, left, lost, self.raw) = (counts.lists, counts.left, counts.lost, raw)
            songs = (raw["songs"] as? [[String: Any]] ?? []).compactMap { ($0["song"] as? [String: Any])?["id"] as? String }
        }
        var isEmpty: Bool { songs.isEmpty && lists.isEmpty }
    }
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String?, turn: UInt64? }
    private struct State: Decodable { let songs: [Mark], lists: [String], note: String? }
    private struct Place: Decodable { let songs: [AddedRow], lists: [String: [String]], moves: [AddedMove], note: String? }
    private struct Nothing: Decodable { init(from decoder: Decoder) {} }

    static let songsRow = "added tracks"
    let folder: URL, saves: Bool
    private let store: OpaquePointer, lock = NSLock()
    private var marks = [Mark](), homes = Set<String>(), last: UInt64 = 0, said: String?
    private var pairs = [String: [String]]()

    init(_ folder: URL, saves: Bool) {
        (self.folder, self.saves) = (folder, saves)
        var path = folder.path
        store = path.withUTF8 { addedOpen($0.baseAddress, $0.count, saves) }
    }

    deinit { addedClose(store) }

    var room: URL { folder.appendingPathComponent("added") }
    var turn: UInt64 { lock.withLock { last } }
    var songs: [Mark] { lock.withLock { marks } }
    var lists: Set<String> { lock.withLock { homes } }
    var note: String? { lock.withLock { said } }
    var isEmpty: Bool { songs.isEmpty }
    func holds(_ id: String) -> Bool { songs.contains { $0.id == id } }

    private func bytes(_ request: [String: Any]) throws -> Data {
        let request = try JSONSerialization.data(withJSONObject: request)
        var size = 0
        let found = request.withUnsafeBytes { addedAsk(store, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        return found.map { Data(bytes: $0, count: size) } ?? Data()
    }
    private func send<T: Decodable>(_ request: [String: Any]) throws -> T {
        let reply = try JSONDecoder().decode(Reply<T>.self, from: bytes(request))
        if let turn = reply.turn { last = turn }
        guard let answer = reply.ok else { throw SmartFault(errorDescription: reply.error ?? "The tracks could not be added.") }
        return answer
    }
    private func read() {
        guard let state: State = try? send(["do": "state"]) else { return }
        (marks, homes) = (state.songs, Set(state.lists))
        if let note = state.note { said = note }
    }
    func ask<T: Decodable>(_ request: [String: Any]) throws -> T {
        try lock.withLock {
            defer { read() }
            return try send(request)
        }
    }
    func act(_ request: [String: Any]) {
        lock.withLock {
            _ = try? send(request) as Nothing
            read()
        }
    }
    private func plain(_ request: [String: Any]) throws -> Any? {
        try lock.withLock {
            let reply = try JSONSerialization.jsonObject(with: bytes(request)) as? [String: Any]
            if let error = reply?["error"] as? String { throw SmartFault(errorDescription: error) }
            return reply?["ok"]
        }
    }
    var rows: [Any] { isEmpty ? [] : (try? plain(["do": "rows"])) as? [Any] ?? [] }

    func pair(_ plain: LibrarySource, _ hidden: Set<String>) -> Bool {
        let mine = songs.filter { song in !song.sent && !song.back && song.twice != true && !hidden.contains(song.id) && plain.places[song.id].map { plain.tracks[$0].uuid } != song.uuid }
        guard saves, !mine.isEmpty else { return false }
        let near = Set(mine.flatMap { song in (-1...1).map { Int(song.seconds ?? 0) + $0 } })
        let theirs = plain.tracks.filter { near.contains(Int($0.duration)) && !hidden.contains($0.id) }.map { song in (song, EditGroup.allCases.count { !$0.bare(song) }) }
        let found = AddedTwins.find(mine.map { [$0.id, $0.uuid, $0.path, $0.title ?? "", $0.seconds ?? 0] }, theirs.sorted { $0.1 > $1.1 }.map { AddedTwins.row($0.0) })
        var next = [String: [String]]()
        for row in found where row.count == 3 {
            guard let song = mine.first(where: { $0.id == row[0] }), let at = plain.places[row[1]], !AddedTwins.better(song.path, plain.tracks[at].path) else { continue }
            next[song.uuid] = [row[1], row[2]]
        }
        lock.withLock { pairs = next }
        return !next.isEmpty
    }

    func layer(_ plain: LibrarySource, _ removals: Removals, fresh: Bool) -> (source: LibrarySource, moves: [AddedMove], turn: UInt64) {
        lock.withLock {
            guard let state: State = try? send(["do": "state"]) else { return (plain, [], last) }
            (marks, homes) = (state.songs, Set(state.lists))
            if let note = state.note { said = note }
            guard !state.songs.isEmpty || !state.lists.isEmpty else { return (plain, [], last) }
            let wanted = Set(state.songs.map { $0.path.lowercased() })
            var known = [String: String](), paths = [String: [String]]()
            for song in state.songs { if let at = plain.places[song.id] { known[song.id] = plain.tracks[at].uuid } }
            let candidates = wanted.isEmpty ? [] : plain.tracks.filter { wanted.contains($0.path.lowercased()) }.map { [$0.id, $0.uuid, $0.path] }
            let (hidden, kept) = removals.hidden, lists = Set(state.lists)
            for song in fresh ? state.songs : [] where known[song.id] != song.uuid {
                guard let to = pairs[song.uuid], let at = plain.places[to[0]], plain.tracks[at].uuid == to[1], !hidden.contains(to[0]) else { continue }
                paths[song.id] = to
            }
            guard let place: Place = try? send(["do": "place", "fresh": fresh && saves, "known": known, "paths": paths, "candidates": candidates, "hidden": Array(hidden), "kept": Array(kept),
                                                "lists": Dictionary(plain.lists.filter { lists.contains($0.id) }.map { ($0.id, $0.ids) }, uniquingKeysWith: { a, _ in a })]) else { return (plain, [], last) }
            if let note = place.note { said = note }
            if fresh { read() }
            guard !place.songs.isEmpty || !place.lists.isEmpty else { return (plain, place.moves, last) }
            let shelves = place.lists.isEmpty ? plain.lists : plain.lists.map { shelf in
                guard let ids = place.lists[shelf.id] else { return shelf }
                var next = shelf
                next.ids = ids
                return next
            }
            let source = LibrarySource(tracks: place.songs.map(\.song) + plain.tracks, lists: shelves,
                                       facts: plain.facts.joined(place.songs.compactMap { row in row.facts.map { (row.song.id, $0) } }))
            return (source, place.moves, last)
        }
    }

    func plan(_ lib: LibrarySource, songs: Bool, puts: Bool = true, hidden: Set<String>) throws -> Plan {
        guard !isEmpty || !lists.isEmpty else { return Plan() }
        let mine = Dictionary(lib.lists.filter { lists.contains($0.id) }.map { ($0.id, $0.ids) }, uniquingKeysWith: { a, _ in a })
        return try Plan(plain(["do": "plan", "songs": songs, "puts": puts, "hidden": Array(hidden), "lists": mine]) as? [String: Any] ?? [:])
    }

    func rewrite(_ moves: [AddedMove]) -> Bool {
        let pairs = moves.flatMap { [[$0.from, $0.to], [$0.was, $0.uuid]] }.filter { $0[0] != $0[1] }
        guard saves, !pairs.isEmpty, let pairs = try? JSONSerialization.data(withJSONObject: pairs) else { return true }
        var path = folder.path
        return path.withUTF8 { path in pairs.withUnsafeBytes { addedRewrite(path.baseAddress, path.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) } } >= 0
    }
}

extension AddedMove {
    static func revisions(_ moves: [AddedMove], _ plain: LibrarySource, _ history: [Revision]) -> [Revision] {
        let theirs = moves.filter { !$0.own }.compactMap { move in plain.places[move.to].map { plain.tracks[$0] } }
        guard let now = try? LibraryUpdate(LibrarySource(tracks: moves.map(\.song) + theirs, lists: [], facts: .init()), history) else { return [] }
        return moves.compactMap { move in
            guard let old = now.original[move.from], let edited = now.tracks[move.from], let base = move.own ? old.named(move.to, move.uuid) : now.tracks[move.to] else { return nil }
            var next = base
            for group in EditGroup.allCases where !group.same(old, edited) {
                if !move.own, !group.bare(base), history.allSatisfy({ $0.original.id != move.from || $0.analysis || $0.action.hasPrefix(FoundKey.action) || group.same($0.original, $0.proposed) }) { continue }
                group.copy(edited, to: &next)
                guard group == .cues, !move.own, base.bpm > 0 else { continue }
                if group.bare(edited), !group.bare(base) { group.copy(base, to: &next); (next.bpm, next.first) = (edited.bpm, edited.first) }
                let aligned = history.contains { $0.original.id == move.from && !$0.analysis && ($0.original.bpm != $0.proposed.bpm || $0.original.first != $0.proposed.first) }
                if edited.bpm == 0 || !aligned && abs(base.bpm - edited.bpm) < 0.02 { (next.bpm, next.first) = (base.bpm, base.first) }
            }
            if !move.own, base.path != move.song.path { next.fill(edited) }
            return next == base ? nil : Revision(date: Date(), action: "Merge", original: base, proposed: next)
        }
    }
}

extension Song {
    mutating func fill(_ other: Song) {
        for group in EditGroup.allCases where group.bare(self) && !group.bare(other) {
            let (tempo, start) = (bpm, first)
            group.copy(other, to: &self)
            if group == .cues, tempo > 0 { (bpm, first) = (tempo, start) }
        }
    }
}

private extension Song {
    var cues: Bool { !hot.isEmpty || !memory.isEmpty }
    func named(_ id: String, _ uuid: String) -> Song? {
        guard var plain = (try? JSONEncoder().encode(self)).flatMap({ try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }) else { return nil }
        (plain["id"], plain["uuid"]) = (id, uuid)
        return (try? JSONSerialization.data(withJSONObject: plain)).flatMap { try? JSONDecoder().decode(Song.self, from: $0) }
    }
}

extension LibraryUpdate {
    init(_ plain: LibrarySource, _ added: AddedStore, _ removals: Removals, _ history: [Revision], journal: Data? = nil, fresh: Bool) throws {
        let layer = added.layer(plain, removals, fresh: fresh)
        try self.init(layer.source, history, journal: journal)
        (self.plain, moves, turn) = (plain, layer.moves, layer.turn)
        place(removals.place(layer.source, fresh: fresh))
    }

    mutating func place(_ layer: (source: LibrarySource, moves: [AddedMove], turn: UInt64), new rows: [AddedRow] = []) {
        (whole, turn) = (layer.source, layer.turn)
        for row in rows {
            guard let old = original[row.song.id] ?? aside[row.song.id], let edited = tracks[row.song.id] ?? aside[row.song.id] else { continue }
            var next = row.song
            for group in EditGroup.allCases where !group.same(old, edited) {
                group.copy(edited, to: &next)
                if group == .cues, edited.bpm == old.bpm, edited.first == old.first, edited.beats == old.beats { (next.bpm, next.first, next.beats) = (row.song.bpm, row.song.first, row.song.beats) }
            }
            if aside[row.song.id] == nil { tracks[row.song.id] = next } else { aside[row.song.id] = next }
        }
        arrange(cut)
    }
}

extension AddedMove {
    static func single(_ lists: [Shelf], _ moves: [AddedMove]) -> [Shelf] {
        let ids = Set(moves.map(\.to))
        guard !ids.isEmpty else { return lists }
        return lists.map { shelf in
            var seen = Set<String>(), next = shelf
            next.ids = shelf.ids.filter { !ids.contains($0) || seen.insert($0).inserted }
            return next
        }
    }
}

extension AddedStore {
    func settle(_ moves: [AddedMove], _ plain: LibrarySource, _ journal: inout BrowserJournal, _ history: [Revision]) -> [Revision]? {
        guard rewrite(moves) else { return nil }
        let rows = AddedMove.revisions(moves, plain, history)
        guard rows.isEmpty || (try? journal.append(rows, after: history)) != nil else { return nil }
        for move in moves { act(["do": "moved", "from": move.from, "to": move.to, "own": move.own]) }
        return rows
    }
}

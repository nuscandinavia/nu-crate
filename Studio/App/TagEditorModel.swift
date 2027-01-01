import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_songtags_open")
private func tagsOpen(_ input: UnsafePointer<UInt8>?, _ length: Int) -> OpaquePointer?
@_silgen_name("nu_songtags_ask")
private func tagsAsk(_ rows: OpaquePointer?, _ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_songtags_close")
private func tagsClose(_ rows: OpaquePointer?)
@_silgen_name("nu_songtags_shelf")
private func shelfOpen(_ input: UnsafePointer<UInt8>?, _ length: Int) -> OpaquePointer?
@_silgen_name("nu_songtags_suggest")
private func shelfAsk(_ shelf: OpaquePointer?, _ kind: Int, _ role: Int, _ most: Int, _ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_songtags_clear")
private func shelfClose(_ shelf: OpaquePointer?)
@_silgen_name("nu_studio_tagfile_read")
private func tagfileRead(_ path: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct SongTags: Codable, Equatable {
    var title = "", artist = "", album = "", albumArtist = "", remixer = "", originalArtist = "", composer = "", lyricist = "", subtitle = ""
    var label = "", genre = "", key = "", comment = "", isrc = "", released = ""
    var year = 0, track = 0, disc = 0

    init() {}
    init(_ song: Song, camelot: Bool) {
        (title, artist, album, genre) = (song.title, song.artist, song.album, song.genre)
        (albumArtist, remixer, originalArtist, composer) = (song.albumArtist ?? "", song.remixer ?? "", song.originalArtist ?? "", song.composer ?? "")
        (lyricist, subtitle, label, isrc, comment) = (song.lyricist ?? "", song.subtitle ?? "", song.label ?? "", song.isrc ?? "", song.comment ?? "")
        (key, released) = (CueKernel.label(song.key, camelot: camelot), String(song.released.prefix(10)))
        (year, track, disc) = (song.year ?? 0, song.track ?? 0, song.disc ?? 0)
    }

    static func put(_ set: [String: String], on song: inout Song, camelot: Bool) {
        for (field, value) in set {
            switch field {
            case "title": song.title = value
            case "artist": song.artist = value
            case "comment": song.comment = value
            case "released": song.released = value
            case "key": song.key = camelot ? CueKernel.camelot(value) ?? value : value
            case "genre":
                TrackPalette.setGenre(OwnWords.genre(value), on: &song)
            default: if let group = EditGroup(rawValue: field) { song.putFurther(value, group) }
            }
        }
    }
}

final class TagShelf: @unchecked Sendable {
    struct Hint: Decodable { let text: String, lead: Bool }
    private let shelf: OpaquePointer?

    init(_ songs: [Song]) {
        var text = ""
        text.reserveCapacity(songs.count * 80)
        for song in songs {
            for (at, value) in [song.artist, song.albumArtist ?? "", song.remixer ?? "", song.originalArtist ?? "", song.composer ?? "", song.album, song.label ?? "", song.genre].enumerated() {
                if at > 0 { text += "\u{1f}" }
                text += value
            }
            text += "\u{1e}"
        }
        shelf = text.withUTF8 { shelfOpen($0.baseAddress, $0.count) }
    }
    deinit { shelfClose(shelf) }

    func hints(_ kind: Int, _ role: Int, _ typed: String) -> [Hint] {
        var typed = typed
        let data = typed.withUTF8 { bytes in kernelAnswer { shelfAsk(shelf, kind, role, 6, bytes.baseAddress, bytes.count, $0) } }
        return data.flatMap { try? JSONDecoder().decode([Hint].self, from: $0) } ?? []
    }
}

struct TagField: Identifiable {
    let id, label: String
    var source: (kind: Int, role: Int)?
    static let main = [TagField(id: "title", label: "Title"), TagField(id: "artist", label: "Artist", source: (0, 0)),
                       TagField(id: "album", label: "Album", source: (1, 0)), TagField(id: "albumArtist", label: "Album artist", source: (0, 1)),
                       TagField(id: "remixer", label: "Remixer", source: (0, 2)), TagField(id: "label", label: "Label", source: (2, 0)),
                       TagField(id: "genre", label: "Genre", source: (3, 0)), TagField(id: "key", label: "Key"),
                       TagField(id: "released", label: "Release date"), TagField(id: "year", label: "Year"),
                       TagField(id: "track", label: "Track"), TagField(id: "disc", label: "Disc"), TagField(id: "comment", label: "Comments")]
    static let rare = [TagField(id: "originalArtist", label: "Original artist", source: (0, 3)), TagField(id: "composer", label: "Composer", source: (0, 4)),
                       TagField(id: "lyricist", label: "Lyricist", source: (0, 4)), TagField(id: "subtitle", label: "Mix name"), TagField(id: "isrc", label: "ISRC")]
    static let all = Dictionary(uniqueKeysWithValues: (main + rare).map { ($0.id, $0) })
}

enum TagOption: Equatable {
    case value(String), empty, count(Int, Int), same
    var title: String {
        switch self {
        case .value(let text): text.replacingOccurrences(of: "\n", with: " ")
        case .empty: "Leave empty"
        case .count(let first, let last): "Count up, \(first) to \(last)"
        case .same: "Same number for all"
        }
    }
    var quiet: Bool { if case .value = self { false } else { true } }
}

@MainActor final class TagSheet: ObservableObject {
    static let shared = TagSheet()
    struct Shared: Decodable { let text: String, mixed: Bool }
    private struct Change: Decodable { let id: String, set: [String: String] }
    private struct Answer: Decodable { let fields: [String: Shared], problems: [String: String], note: String?, changed: Int, changes: [Change], values: [String] }
    private struct Ask: Encodable { var set: [String: String], count: Bool, changes = false, values: String?, monthFirst: Bool }
    private struct Draft { var typed: [String: String], counting: Bool }
    private struct Totals: Decodable {
        struct Tags: Decodable { let tracks, discs: Int? }
        let tags: Tags?
    }

    @Published private(set) var ids = [String]()
    @Published private(set) var fields = [String: Shared]()
    @Published private(set) var typed = [String: String]()
    @Published private(set) var counting = false
    @Published private(set) var changed = 0
    @Published private(set) var note: String?
    @Published private(set) var focus: String?
    @Published private(set) var rows = [TagOption]()
    @Published private(set) var picked: Int?
    @Published private(set) var lead = false
    @Published private(set) var totals = [String: Int]()
    @Published private var wrong = Set<String>()
    @Published private var saveProblem: String?
    @Published var more = false

    private weak var lib: Library?
    private var songs: OpaquePointer?
    private var problems = [String: String]()
    private var kept = [String: Draft]()
    private var camelot = true
    private(set) var shelf: TagShelf?
    private var stale = true
    private var reading: Task<Void, Never>?
    let views = NSMapTable<NSString, TagInput>.strongToWeakObjects()
    weak var area: NSView?
    static let row: CGFloat = 30, edge: CGFloat = 5

    var several: Bool { ids.count > 1 }
    var dirty: Bool { !typed.isEmpty || counting }
    var order: [String] { (TagField.main + (more ? TagField.rare : [])).map(\.id).filter { !several || $0 != "title" } }
    var problem: String? { (TagField.main + TagField.rare).lazy.map(\.id).first { wrong.contains($0) && problems[$0] != nil }.flatMap { problems[$0] } ?? saveProblem }
    func text(_ field: String) -> String { typed[field] ?? fields[field]?.text ?? "" }
    func prompt(_ field: String) -> String {
        if field == "track", counting { return typed[field] == nil ? "1" : "" }
        if let typed = typed[field] { return typed.isEmpty && several ? "Empty for all" : "" }
        return fields[field]?.mixed == true ? "Mixed" : ""
    }
    func suffix(_ field: String) -> String {
        if field == "track", counting { return "to \((Int(text("track")) ?? 1) + ids.count - 1)" }
        guard let total = totals[field], let own = Int(text(field)), own <= total else { return "" }
        return "of \(total)"
    }

    func open(_ wanted: [String], in lib: Library) {
        leave()
        self.lib = lib
        camelot = UserDefaults.standard.object(forKey: CueKernel.notation) as? Bool ?? true
        struct Row: Encodable { let id: String, tags: SongTags }
        let found = wanted.compactMap { id in lib.tracks[id].map { Row(id: id, tags: SongTags($0, camelot: camelot)) } }
        ids = found.map(\.id)
        tagsClose(songs)
        songs = (try? JSONEncoder().encode(found)).flatMap { $0.withUnsafeBytes { tagsOpen($0.bindMemory(to: UInt8.self).baseAddress, $0.count) } }
        let draft = kept[place]
        (typed, counting, wrong, totals) = (draft?.typed ?? [:], draft?.counting ?? false, [], [:])
        measure()
        if TagField.rare.contains(where: { typed[$0.id] != nil }) { more = true }
        readTotals()
        if stale { gather() }
    }
    private func gather() {
        guard let songs = lib?.tracks.values else { return }
        stale = false
        Task.detached(priority: .userInitiated) {
            let made = TagShelf(songs)
            await MainActor.run { self.shelf = made }
        }
    }
    func shut() {
        leave()
        keep()
        reading?.cancel()
        tagsClose(songs)
        (songs, shelf, stale) = (nil, nil, true)
    }
    private var place: String { ids.joined(separator: " ") }
    private func keep() { kept[place] = dirty ? Draft(typed: typed, counting: counting) : nil }

    private func readTotals() {
        reading?.cancel()
        guard !several, let id = ids.first, let path = lib?.tracks[id]?.path else { return }
        reading = Task { [weak self] in
            let found = await Task.detached(priority: .userInitiated) { () -> Totals? in
                var path = path
                return path.withUTF8 { bytes in kernelAnswer { tagfileRead(bytes.baseAddress, bytes.count, $0) } }.flatMap { try? JSONDecoder().decode(Totals.self, from: $0) }
            }.value
            guard let self, !Task.isCancelled, self.ids == [id] else { return }
            self.totals = ["track": found?.tags?.tracks ?? 0, "disc": found?.tags?.discs ?? 0].filter { $0.value > 0 }
        }
    }

    private func ask(_ set: [String: String], changes: Bool = false, values: String? = nil) -> Answer? {
        let monthFirst = set["released"]?.contains("/") == true && Region.monthFirst()
        guard let data = try? JSONEncoder().encode(Ask(set: set, count: counting, changes: changes, values: values, monthFirst: monthFirst)) else { return nil }
        return data.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            return kernelAnswer { tagsAsk(songs, bytes.baseAddress, bytes.count, $0) }
        }.flatMap { try? JSONDecoder().decode(Answer.self, from: $0) }
    }
    private func measure() {
        saveProblem = nil
        guard let answer = ask(typed) else { return }
        (fields, problems, note, changed) = (answer.fields, answer.problems, answer.note, answer.changed)
    }

    func type(_ text: String, in field: String) {
        let shorter = self.text(field).hasPrefix(text)
        put(text, in: field)
        wrong.remove(field)
        suggest(field, text, lead: !shorter)
    }
    private func put(_ text: String, in field: String) {
        var rest = typed
        rest[field] = nil
        if let plain = ask(rest)?.fields[field], plain.text == text { typed[field] = nil } else { typed[field] = text }
        if field == "track", counting { typed[field] = text.isEmpty ? nil : text }
        measure()
    }

    private func suggest(_ field: String, _ text: String, lead wanted: Bool) {
        picked = nil
        lead = false
        guard focus == field else { rows = []; return }
        if field == "track", several {
            let first = Int(text) ?? 1
            rows = counting ? [.same] : [.count(first, first + ids.count - 1)]
            if !counting, text.isEmpty, fields[field]?.mixed == true { rows.append(.empty) }
            return
        }
        guard !text.isEmpty else {
            rows = fields[field]?.mixed == true && typed[field] == nil ? (ask(typed, values: field)?.values ?? []).map { TagOption.value($0) } + [.empty] : []
            return
        }
        guard let source = TagField.all[field]?.source, let hints = shelf?.hints(source.kind, source.role, text) else { rows = []; return }
        rows = hints.map { .value($0.text) }
        lead = wanted && hints.first?.lead == true
    }

    func enter(_ field: String) {
        guard focus != field else { return }
        focus = field
        rows = []
        if several, field == "track" || text(field).isEmpty { suggest(field, text(field), lead: false) }
    }
    func leave(_ field: String) {
        var chosen: Int?
        if let event = NSApp.currentEvent, event.type == .leftMouseDown, let area, area.window === event.window, !rows.isEmpty {
            let at = area.convert(event.locationInWindow, from: nil)
            if area.bounds.contains(at) { chosen = min(max(Int((at.y - Self.edge) / Self.row), 0), rows.count - 1) }
        }
        if chosen == nil { settle(field) }
        DispatchQueue.main.async { [weak self] in
            guard let self, focus == field, let view = views.object(forKey: field as NSString), view.currentEditor() == nil else { return }
            if let chosen, take(chosen) {
                view.window?.makeFirstResponder(view)
                view.currentEditor()?.selectedRange = NSRange(location: (text(field) as NSString).length, length: 0)
            } else { (focus, rows, picked, lead) = (nil, [], nil, false) }
        }
    }
    private func leave() {
        if let focus { settle(focus) }
        (focus, rows, picked, lead) = (nil, [], nil, false)
    }
    private func settle(_ field: String) {
        if problems[field] != nil { wrong.insert(field) } else if typed[field] != nil, let tidy = fields[field] {
            let text = field == "key" && camelot ? CueKernel.camelot(tidy.text) ?? tidy.text : tidy.text
            if text != typed[field], !(field == "track" && counting) { put(text, in: field) }
        }
    }

    func pick(_ step: Int) {
        guard !rows.isEmpty else { return }
        let next = (picked ?? (step > 0 ? -1 : rows.count)) + step
        picked = rows.indices.contains(next) ? next : nil
    }
    @discardableResult func take(_ at: Int? = nil) -> Bool {
        guard let at = at ?? picked ?? (lead ? 0 : nil), rows.indices.contains(at), let field = focus else { return false }
        switch rows[at] {
        case .value(let text): put(text, in: field)
        case .empty:
            typed[field] = ""
            measure()
        case .count(let first, _):
            (counting, typed[field]) = (true, "\(first)")
            measure()
        case .same:
            counting = false
            put(text(field), in: field)
        }
        (rows, picked, lead) = ([], nil, false)
        return true
    }
    func step(_ by: Int) {
        let order = order, at = focus.flatMap(order.firstIndex)
        let next = at.map { ($0 + by + order.count) % order.count } ?? (by > 0 ? 0 : order.count - 1)
        go(to: order[next])
    }
    private func go(to field: String, again: Bool = true) {
        if let view = views.object(forKey: field as NSString), let window = view.window { window.makeFirstResponder(view) }
        else if again { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.go(to: field, again: false) } }
    }

    func revert() {
        leave()
        (typed, counting, wrong) = ([:], false, [])
        measure()
    }
    @discardableResult func save(close: Bool = true) -> Bool {
        if let focus { settle(focus) }
        guard let lib, let answer = ask(typed, changes: true) else { return false }
        if let bad = order.first(where: { answer.problems[$0] != nil }) ?? answer.problems.keys.first {
            wrong.formUnion(answer.problems.keys)
            if TagField.rare.contains(where: { $0.id == bad }), !more { more = true }
            go(to: bad)
            return false
        }
        var sets = Dictionary(uniqueKeysWithValues: answer.changes.map { ($0.id, $0.set) })
        if several {
            for (id, text) in lib.withTags(sets.compactMap { id, set in set["comment"].map { (id, $0) } }) { sets[id]?["comment"] = text }
        }
        let camelot = camelot
        guard lib.patchInfo(ids: answer.changes.map(\.id), update: { song in SongTags.put(sets[song.id] ?? [:], on: &song, camelot: camelot) }) else {
            saveProblem = lib.message
            return false
        }
        saveProblem = nil
        (typed, counting, wrong) = ([:], false, [])
        keep()
        if !sets.isEmpty { stale = true }
        if close, lib.panel == .tags { lib.panel = nil }
        return true
    }

    func beside(_ by: Int) -> BrowserEntry? {
        guard let lib, !several, let id = ids.first, let at = lib.selected == id ? lib.selectedIndex : lib.entries.firstIndex(where: { $0.track == id }) else { return nil }
        let real = { (entry: BrowserEntry) in lib.tracks[entry.track] != nil }
        return by > 0 ? lib.entries[(at + 1)...].first(where: real) : lib.entries[..<at].last(where: real)
    }
    func turn(_ by: Int) {
        guard let lib, let next = beside(by), save(close: false) else { return }
        let field = focus
        lib.select(next)
        open([next.track], in: lib)
        if let field { DispatchQueue.main.async { [weak self] in self?.go(to: field) } }
    }
}

extension Library {
    func editTags(_ ids: [String]) {
        guard panel == nil, ids.contains(where: { tracks[$0] != nil }) else { return }
        TagSheet.shared.open(ids, in: self)
        panel = .tags
    }
}

import AppKit
import StudioKit

@_silgen_name("nu_mytags_open")
private func tagsOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ saves: Bool) -> OpaquePointer
@_silgen_name("nu_mytags_ask")
private func tagsAsk(_ all: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_mytags_take")
private func tagsTake(_ new: OpaquePointer, _ old: OpaquePointer)
@_silgen_name("nu_mytags_close")
private func tagsClose(_ all: OpaquePointer)

struct MyTag: Decodable, Equatable, Identifiable { let id: UInt32, name: String, count: Int }
struct MyTagGroup: Decodable, Equatable, Identifiable { let id: UInt32, name: String, tags: [MyTag], said: Bool }
struct MyTagNote: Codable, Equatable { let track, field, was, now: String }

struct MyTagHeard: Decodable, Equatable {
    var tags = 0, songs = 0
    var line: String { (tags == 1 ? "1 tag" : "\(tags.formatted()) tags") + ", " + trackCount(songs) }
}

struct MyTagWait: Decodable, Equatable {
    var tags = 0, songs = 0, new = 0, renamed = 0, categories = 0, moved = 0, deleted = 0, ordered = 0
    var isEmpty: Bool { self == MyTagWait() }
    var count: Int { isEmpty ? 0 : max(1, tags) }
    var title: String { tags == 0 ? "New order of tags" : tags == 1 ? "1 changed tag" : "\(tags.formatted()) changed tags" }
    var line: String {
        let parts = [(new, "new"), (renamed, "renamed"), (deleted, "deleted"), (moved, "moved")].filter { $0.0 > 0 }.map { "\($0.formatted()) \($1)" }
        let groups = categories == 0 ? [] : [categories == 1 ? "1 category renamed" : "\(categories.formatted()) categories renamed"]
        let order = ordered > 0 && moved == 0 && tags > 0 ? ["new order"] : []
        return (parts + groups + order + (songs > 0 ? [trackCount(songs)] : [])).joined(separator: ", ")
    }
}

struct TagFilter: Equatable {
    var ids = [UInt32](), all = false
    var isEmpty: Bool { ids.isEmpty }
}

final class MyTagStore: @unchecked Sendable {
    struct Link: Decodable {
        let track: String, on, off: [UInt32]
        init(from decoder: Decoder) throws {
            var row = try decoder.unkeyedContainer()
            (track, on, off) = (try row.decode(String.self), try row.decode([UInt32].self), try row.decode([UInt32].self))
        }
    }
    struct State: Decodable {
        let groups: [MyTagGroup], texts: [String: String], links: [Link], pending: MyTagWait, heard: MyTagHeard, note: String?, ready: Bool
    }
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String? }
    private let store: OpaquePointer, folder: URL, saves: Bool

    init(_ folder: URL, saves: Bool) {
        (self.folder, self.saves) = (folder, saves)
        var path = folder.path
        store = path.withUTF8 { tagsOpen($0.baseAddress, $0.count, saves) }
    }

    deinit { tagsClose(store) }

    func renewed() -> MyTagStore { MyTagStore(folder, saves: saves) }
    func take(_ old: MyTagStore) { tagsTake(store, old.store) }

    private func send(_ request: [String: Any]) throws -> Data {
        let request = try JSONSerialization.data(withJSONObject: request)
        var size = 0
        let found = request.withUnsafeBytes { tagsAsk(store, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        return found.map { Data(bytes: $0, count: size) } ?? Data()
    }
    func ask<T: Decodable>(_ request: [String: Any]) throws -> T {
        let reply = try JSONDecoder().decode(Reply<T>.self, from: send(request))
        guard let answer = reply.ok else { throw SmartFault(errorDescription: reply.error ?? "The My Tag change could not be saved.") }
        return answer
    }
    func act(_ request: [String: Any]) { _ = try? send(request) }
    func plan(without out: Set<String> = [], said: Bool = false, only: Bool = false) -> [String: Any]? { ((try? JSONSerialization.jsonObject(with: send(["do": "plan", "without": Array(out), "said": said, "only": only]))) as? [String: Any])?["ok"] as? [String: Any] }
}

@MainActor final class MyTags: ObservableObject {
    enum Naming: Equatable { case tag(UInt32), group(UInt32), new(UInt32) }

    static let row = "changed tags", said = "tags in comments", name = "My Tag", limit = 50
    nonisolated static let comments = "studio.myTagComments"
    nonisolated static let commented = false
    @Published private(set) var groups = [MyTagGroup]()
    @Published var open = false { didSet { if !open { naming = nil } } }
    @Published var naming: Naming?
    @Published var asking: MyTag?
    private(set) var texts = [String: String](), wait = MyTagWait(), heard = MyTagHeard(), ready = false, note: String?
    fileprivate(set) var writing = false
    private(set) var store: MyTagStore
    private(set) var links = [MyTagStore.Link]()
    private var fitting: (filter: TagFilter, tracks: Set<String>)?, marking: (ids: [String], count: [UInt32: Int])?

    init(_ store: MyTagStore) { self.store = store }

    var tags: [MyTag] { groups.flatMap(\.tags) }
    var own: [MyTagGroup] { groups.filter { !$0.said } }
    func isLoose(_ id: UInt32) -> Bool { groups.last.map { $0.said && $0.tags.contains { $0.id == id } } ?? false }
    func tag(_ id: UInt32) -> MyTag? { groups.lazy.flatMap(\.tags).first { $0.id == id } }
    func group(of id: UInt32) -> MyTagGroup? { groups.first { $0.tags.contains { $0.id == id } } }

    func renew(_ next: MyTagStore) {
        next.take(store)
        store = next
    }

    func read() {
        guard let state: MyTagStore.State = try? store.ask(["do": "state"]) else { return }
        (texts, links, wait, heard, ready, note) = (state.texts, state.links, state.pending, state.heard, state.ready, state.note)
        (fitting, marking) = (nil, nil)
        if groups != state.groups { groups = state.groups }
    }

    func marks(_ ids: [String]) -> [UInt32: Int] {
        if let marking, marking.ids == ids { return marking.count }
        let found: [String: Int] = (try? store.ask(["do": "marks", "tracks": ids])) ?? [:]
        let count = Dictionary(uniqueKeysWithValues: found.compactMap { id, count in UInt32(id).map { ($0, count) } })
        marking = (ids, count)
        return count
    }

    func fits(_ filter: TagFilter) -> Set<String> {
        if let fitting, fitting.filter == filter { return fitting.tracks }
        let found: [String] = (try? store.ask(["do": "fits", "tags": filter.ids, "all": filter.all])) ?? []
        fitting = (filter, Set(found))
        return fitting!.tracks
    }

    func title(_ filter: TagFilter) -> String {
        let names = filter.ids.compactMap { tag($0)?.name }
        return names.count > 2 ? "\(names.count) tags" : names.joined(separator: filter.all ? " + " : " or ")
    }

    func retreat() -> Bool {
        guard open else { return false }
        if naming != nil { naming = nil } else { open = false }
        return true
    }

    var last: UInt64 { (try? store.ask(["do": "last"])) ?? 0 }
}

extension MyTag {
    @MainActor var unasked: Bool { count == 0 }
}

extension SmartStore {
    @MainActor func tags(_ all: MyTags) -> Bool {
        guard all.ready else { return false }
        let groups = all.own.map { [$0.name, $0.tags.map { [$0.id, $0.name] as [Any] }] as [Any] }
        let changed: Int? = try? ask(["do": "tags", "groups": groups, "links": all.links.map { [$0.track, $0.on, $0.off] as [Any] }])
        return changed ?? 0 > 0
    }
}

extension Library {
    private struct Done: Decodable { let step: UInt64?, id: UInt32?, tracks: [String] }
    private struct Back: Decodable { let done: Bool, tracks: [String]?, notes: [MyTagNote]?, written: Bool? }
    private struct Text: Decodable {
        let track, text: String
        init(from decoder: Decoder) throws {
            var row = try decoder.unkeyedContainer()
            (track, text) = (try row.decode(String.self), try row.decode(String.self))
        }
    }

    func tagText(_ id: String) -> String? { mytags.texts[id] ?? catalog.facts[id]?.tags }

    func showMyTags() {
        let before = mytags.texts
        mytags.read()
        if let note = mytags.note { message = note }
        let now = mytags.texts, moved = Set(before.keys).union(now.keys).filter { before[$0] != now[$0] }
        if smart.tags(mytags) { showSmart() }
        tagsMoved(moved)
    }

    func renewMyTags(_ next: MyTagStore?) {
        if let next { mytags.renew(next) }
        mytags.store.act(["do": "host", "ids": added.songs.map(\.id)])
        hearTags(tracks.values.lazy.compactMap { song in song.comment.flatMap { $0.contains("/*") ? (song.id, $0) : nil } }, whole: true)
        mytags.store.act(["do": "without", "ids": Array(cut.songs)])
        let bare = matchTags()
        mytags.read()
        if next != nil, let note = mytags.note { message = note }
        if !bare.isEmpty { RunLoop.main.perform { [weak self] in MainActor.assumeIsolated { self?.commentTags(bare) } } }
    }

    @discardableResult private func matchTags(_ step: UInt64? = nil) -> [String] {
        guard mytags.commentsOn else { return [] }
        var request: [String: Any] = ["do": "match"]
        request["step"] = step
        return (try? mytags.store.ask(request)) ?? []
    }

    private func commentTags(_ ids: [String]) {
        if mytags.commentsOn { _ = comment(texts(ids, on: true, panel: true)) }
    }

    @discardableResult func hearTags(_ songs: some Sequence<(String, String)>, whole: Bool = false, edited: Bool = false) -> Bool {
        (try? mytags.store.ask(["do": "hear", "tracks": songs.map { [$0.0, $0.1] }, "whole": whole, "edited": edited])) ?? false
    }

    func withTags(_ rows: [(id: String, text: String)]) -> [String: String] {
        let rows = rows.compactMap { row in tracks[row.id].map { [row.id, $0.comment ?? "", row.text] } }
        let kept: [Text] = (try? mytags.store.ask(["do": "keep", "tracks": rows])) ?? []
        return Dictionary(kept.map { ($0.track, $0.text) }, uniquingKeysWith: { a, _ in a })
    }

    func setComments(_ ids: [String], _ text: String) {
        let kept = ids.count > 1 ? withTags(ids.map { ($0, text) }) : [:]
        patchInfo(ids: ids) { $0.comment = kept[$0.id] ?? text }
    }

    private func write(_ ids: [String], _ update: (inout Song) -> Void) -> [MyTagNote] {
        let before = ids.compactMap { tracks[$0] }
        mytags.writing = true
        defer { mytags.writing = false }
        patchInfo(ids: ids, remember: false, update: update)
        return before.flatMap { was -> [MyTagNote] in
            guard let now = tracks[was.id] else { return [] }
            return [("style", was.style, now.style), ("comment", was.comment, now.comment)].filter { $0.1 ?? "" != $0.2 ?? "" }
                .map { MyTagNote(track: was.id, field: $0.0, was: $0.1 ?? "", now: $0.2 ?? "") }
        }
    }

    private func texts(_ ids: [String], on: Bool, panel: Bool) -> [String: String] {
        let rows = ids.compactMap { id in tracks[id].map { [id, $0.comment ?? ""] } }
        let found: [Text] = (try? mytags.store.ask(["do": "comments", "tracks": rows, "on": on, "panel": panel])) ?? []
        return Dictionary(found.map { ($0.track, $0.text) }, uniquingKeysWith: { a, _ in a })
    }

    private func comment(_ texts: [String: String]) -> [MyTagNote] {
        texts.isEmpty ? [] : write(Array(texts.keys)) { song in if let text = texts[song.id] { song.comment = text } }
    }

    private func finish(_ step: UInt64?, _ touched: [String], _ notes: [MyTagNote]) {
        let notes = notes + comment(texts(touched, on: mytags.commentsOn, panel: false))
        hearTags([])
        var step = step
        if !notes.isEmpty { step = noted(step, notes) ?? step }
        matchTags(step)
        showMyTags()
        if let step { pushMyTags(step) }
    }

    private func noted(_ step: UInt64?, _ notes: [MyTagNote], written: Bool? = nil) -> UInt64? {
        var request: [String: Any] = ["do": "noted", "notes": notes.map { ["track": $0.track, "field": $0.field, "was": $0.was, "now": $0.now] }]
        request["step"] = step
        request["written"] = written
        return try? mytags.store.ask(request)
    }

    @discardableResult private func tagEdit(_ request: [String: Any], _ notes: [MyTagNote] = []) -> UInt32? {
        do {
            let done: Done = try mytags.store.ask(request)
            guard done.step != nil || !notes.isEmpty else { return done.id }
            finish(done.step, Array(Set(done.tracks).union(notes.map(\.track))), notes)
            return done.id
        } catch {
            message = error.localizedDescription
            if !notes.isEmpty { finish(nil, notes.map(\.track), notes) }
            return nil
        }
    }

    var filtered: String {
        let parts = [playFilter == "All" ? "" : playFilter, mytags.title(tagFilter)].filter { !$0.isEmpty }
        return parts.joined(separator: " · ")
    }

    func setTag(_ tag: UInt32, _ on: Bool, _ ids: [String]) {
        let ids = ids.filter { tracks[$0] != nil }
        guard !ids.isEmpty else { return }
        tagEdit(["do": "tick", "tag": tag, "on": on, "tracks": ids])
    }

    @discardableResult func makeTag(_ group: UInt32, _ name: String) -> UInt32? { tagEdit(["do": "create", "group": group, "name": name]) }
    func renameTag(_ id: UInt32, _ name: String) { tagEdit(["do": "rename", "id": id, "name": name]) }
    func deleteTag(_ id: UInt32) { tagEdit(["do": "delete", "id": id]) }
    func askDelete(_ tag: MyTag) { if tag.unasked { deleteTag(tag.id) } else { mytags.asking = tag } }
    func moveTag(_ id: UInt32, to group: UInt32, at place: Int) { tagEdit(["do": "move", "id": id, "group": group, "at": max(0, place)]) }

    func undoMyTags(_ step: UInt64?) -> Bool {
        let back: Back
        do {
            var request: [String: Any] = ["do": "undo"]
            request["step"] = step
            back = try mytags.store.ask(request)
        } catch { message = error.localizedDescription; return true }
        guard back.done else { return false }
        var settled = Set<String>()
        for (field, path) in [("style", \Song.style), ("comment", \Song.comment)] as [(String, WritableKeyPath<Song, String?>)] {
            let notes = Dictionary((back.notes ?? []).filter { $0.field == field && tracks[$0.track]?[keyPath: path] ?? "" == $0.now }.map { ($0.track, $0.was) },
                                   uniquingKeysWith: { a, _ in a })
            guard !notes.isEmpty else { continue }
            _ = write(Array(notes.keys)) { song in
                if let was = notes[song.id] { song[keyPath: path] = field == "style" && was.isEmpty ? nil : was }
            }
            if field == "comment" { settled = Set(notes.keys) }
        }
        if let written = back.written { mytags.keepComments(!written) }
        _ = comment(texts((back.tracks ?? []).filter { !settled.contains($0) }, on: mytags.commentsOn, panel: false))
        hearTags([])
        showMyTags()
        return true
    }

    private func commentTexts(_ on: Bool) -> [String: String] {
        let tagged: [String] = (try? mytags.store.ask(["do": "tagged"])) ?? []
        return texts(tagged, on: on, panel: true)
    }
    func tagCommentCount(_ on: Bool) -> Int { commentTexts(on).count }
    func setTagComments(_ on: Bool) {
        let next = commentTexts(on), new = on != mytags.commentsOn
        guard new || !next.isEmpty || on && mytags.heard.songs > 0 else { return }
        let step: UInt64? = try? mytags.store.ask(on ? ["do": "adopt"] : ["do": "adopt", "tracks": Array(next.keys)])
        let notes = comment(next)
        mytags.keepComments(on)
        hearTags([])
        showMyTags()
        if let step = noted(step, notes, written: new ? on : nil) { pushMyTags(step) }
        objectWillChange.send()
    }

    func tagRequest(without out: Set<String> = [], own: Bool = true, said: Bool = false) -> [String: Any]? {
        guard own && !mytags.wait.isEmpty || said && mytags.heard.songs > 0, var plan = mytags.store.plan(without: out, said: said, only: !own) else { return nil }
        let links = ["on", "off"].flatMap { plan[$0] as? [[String]] ?? [] }
        plan["songs"] = Dictionary(links.compactMap { link in link.last.flatMap { original[$0] }.map { ($0.id, $0.uuid) } }, uniquingKeysWith: { a, _ in a })
        return plan
    }
}

extension MyTags {
    var commentsOn: Bool { UserDefaults.standard.object(forKey: Self.comments) as? Bool ?? Self.commented }
    func keepComments(_ on: Bool) { UserDefaults.standard.set(on, forKey: Self.comments) }
}

extension TrackMenu {
    static func tags(_ ids: [String], _ lib: Library) -> [NSMenuItem] {
        let all = lib.mytags, marks = all.marks(ids), flat = all.tags.count <= 40
        let groups = all.groups.map { MyTagGroup(id: $0.id, name: $0.name, tags: $0.said ? $0.tags.filter { marks[$0.id] ?? 0 > 0 } : $0.tags, said: $0.said) }.filter { !$0.tags.isEmpty }
        let on = all.tags.filter { marks[$0.id] ?? 0 > 0 }
        let delete = NSMenuItem(title: "Delete tag", action: nil, keyEquivalent: ""), names = NSMenu()
        on.forEach { tag in names.addItem(BrowserMenuItem(tag.name + "…") { lib.askDelete(tag) }) }
        delete.submenu = names
        return groups.enumerated().flatMap { n, group -> [NSMenuItem] in
            let tags = group.tags.map { tag in
                let count = marks[tag.id] ?? 0, item = BrowserMenuItem(tag.name, checked: count == ids.count) { lib.setTag(tag.id, count < ids.count, ids) }
                if count > 0, count < ids.count { item.state = .mixed }
                return item
            }
            guard flat else {
                let item = NSMenuItem(title: group.name, action: nil, keyEquivalent: ""), list = NSMenu()
                tags.forEach(list.addItem)
                item.submenu = list
                item.state = tags.contains { $0.state != .off } ? .mixed : .off
                return [item]
            }
            return (n > 0 ? [.separator()] : []) + (groups.count > 1 ? [NSMenuItem.sectionHeader(title: group.name)] : []) + tags
        } + (on.isEmpty ? [] : [.separator(), delete])
    }
}

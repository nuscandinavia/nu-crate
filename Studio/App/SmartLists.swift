import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_studio_smart_open")
private func smartOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ saves: Bool, _ today: UnsafePointer<UInt8>?, _ size: Int) -> OpaquePointer
@_silgen_name("nu_studio_smart_ask")
private func smartAsk(_ smart: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_studio_smart_members")
private func smartMembers(_ smart: OpaquePointer, _ id: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt32>?
@_silgen_name("nu_studio_smart_take")
private func smartTake(_ new: OpaquePointer, _ old: OpaquePointer)
@_silgen_name("nu_studio_smart_close")
private func smartClose(_ smart: OpaquePointer)

struct SmartRow: Codable, Equatable {
    var property = "genre", `operator` = 8, left = "", right = "", unit = "", kept: Int?
}

struct SmartDraft: Codable, Equatable {
    var name = "", all = true, rows = [SmartRow()]
}

struct SmartWords: Decodable {
    struct Operator: Decodable, Hashable { let id: Int, label: String }
    struct Property: Decodable { let name, label, kind: String, operators: [Operator] }
    struct Tag: Decodable { let id, name, group: String, gone: Bool }
    struct Tint: Decodable { let id: Int, name: String }
    let properties: [Property], tags: [Tag], colors: [Tint], keys, genres: [String]
    func property(_ name: String) -> Property? { properties.first { $0.name == name } }
}

struct SmartSide: Decodable, Equatable { let name, folder: String, all: Bool, lines: [String], tracks: Int }
struct SmartChange: Decodable, Identifiable, Equatable { let id, state, name: String, moved: Bool, mine, theirs: SmartSide? }

struct SmartFault: LocalizedError {
    let errorDescription: String?
}

final class SmartStore: @unchecked Sendable {
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String? }
    private struct Entry: Decodable { let id, parent: String, order: Int, name, state: String?, stale: Bool }
    private struct Tree: Decodable { let lists: [Entry], gone: [String], waiting, clash: Int, note: String?, ready: Bool }
    private struct Edit: Encodable {
        let id: String
        var title, artist, genre, key, comment, label, released: String?
        var rating, color: Int?
        var bpm: Double?
        var album, albumArtist, composer, remixer, subtitle, originalArtist: String?
        var year: Int?
    }
    private struct Edits: Encodable {
        let `do` = "edits", tracks: [Edit]
    }
    private let store: OpaquePointer, folder: URL, saves: Bool
    private var tracks = [String](), members = [String: [String]](), hosts = false
    private(set) var states = [String: String](), shelves = [String: Shelf]()
    private(set) var waiting = 0, clash = 0, ready = false, note: String?

    init(_ folder: URL, saves: Bool) {
        (self.folder, self.saves) = (folder, saves)
        var path = folder.path, day = Self.today
        store = path.withUTF8 { path in day.withUTF8 { smartOpen(path.baseAddress, path.count, saves, $0.baseAddress, $0.count) } }
        tracks = (try? ask(["do": "tracks"])) ?? []
    }

    var colors: [String] {
        struct Found: Decodable { let colors: [SmartWords.Tint] }
        guard let found: Found = try? ask(["do": "words"]) else { return [] }
        return (1...8).map { n in found.colors.first { $0.id == n }?.name ?? "" }
    }

    deinit { smartClose(store) }

    static var today: String {
        let now = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: Date())
        return String(format: "%04d-%02d-%02d", now.year ?? 0, now.month ?? 0, now.day ?? 0)
    }

    func renewed() -> SmartStore { SmartStore(folder, saves: saves) }
    func take(_ old: SmartStore) { smartTake(store, old.store) }

    private func send(_ request: Data) -> Data {
        var size = 0
        let reply = request.withUnsafeBytes { smartAsk(store, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        return reply.map { Data(bytes: $0, count: size) } ?? Data()
    }
    func ask<T: Decodable>(_ request: [String: Any]) throws -> T {
        let reply = try JSONDecoder().decode(Reply<T>.self, from: send(JSONSerialization.data(withJSONObject: request)))
        guard let answer = reply.ok else { throw SmartFault(errorDescription: reply.error ?? "The intelligent playlist could not be read.") }
        return answer
    }
    func act(_ request: [String: Any]) throws {
        let reply = try JSONDecoder().decode(Reply<Bool>.self, from: send(JSONSerialization.data(withJSONObject: request)))
        if let error = reply.error { throw SmartFault(errorDescription: error) }
    }
    func plan(_ ids: [String]) throws -> Data {
        let reply = try JSONSerialization.jsonObject(with: send(JSONSerialization.data(withJSONObject: ["do": "plan", "ids": ids]))) as? [String: Any]
        guard let plan = reply?["ok"] else { throw SmartFault(errorDescription: reply?["error"] as? String) }
        return try JSONSerialization.data(withJSONObject: plan)
    }
    func changes() -> [SmartChange] {
        struct Found: Decodable { let changes: [SmartChange] }
        return ((try? ask(["do": "changes"])) as Found?)?.changes ?? []
    }
    static func plain(_ draft: SmartDraft) -> Any {
        (try? JSONSerialization.jsonObject(with: JSONEncoder().encode(draft))) ?? [String: Any]()
    }

    func follow(_ ids: some Sequence<String>, _ now: TrackTable<Song>, _ was: TrackTable<Song>) -> Bool {
        let edits = ids.compactMap { id -> Edit? in
            guard let song = now[id], let old = was[id] else { return nil }
            func pick<T: Equatable>(_ field: KeyPath<Song, T>) -> T? { song[keyPath: field] == old[keyPath: field] ? nil : song[keyPath: field] }
            return Edit(id: id, title: pick(\.title), artist: pick(\.artist), genre: pick(\.genre), key: pick(\.key),
                        comment: pick(\.comment).map { $0 ?? "" }, label: pick(\.label).map { $0 ?? "" }, released: pick(\.released),
                        rating: pick(\.rating), color: pick(\.color), bpm: pick(\.tempo),
                        album: pick(\.album), albumArtist: pick(\.albumArtist).map { $0 ?? "" }, composer: pick(\.composer).map { $0 ?? "" },
                        remixer: pick(\.remixer).map { $0 ?? "" }, subtitle: pick(\.subtitle).map { $0 ?? "" },
                        originalArtist: pick(\.originalArtist).map { $0 ?? "" }, year: pick(\.year).map { $0 ?? 0 })
        }
        guard ready || !tracks.isEmpty, !edits.isEmpty, let bytes = try? JSONEncoder().encode(Edits(tracks: edits)) else { return false }
        return ((try? JSONDecoder().decode(Reply<Int>.self, from: send(bytes)))?.ok ?? 0) > 0
    }

    func host(_ rows: [Any]) {
        guard hosts || !rows.isEmpty else { return }
        hosts = !rows.isEmpty
        let _: Int? = try? ask(["do": "host", "rows": rows])
        tracks = (try? ask(["do": "tracks"])) ?? tracks
    }

    func without(_ ids: Set<String>) { let _: Int? = try? ask(["do": "without", "ids": Array(ids)]) }

    func day() { try? act(["do": "day", "today": Self.today]) }

    func lists(_ base: [Shelf]) -> [Shelf] {
        guard let tree: Tree = try? ask(["do": "state"]) else { return base }
        (waiting, clash, ready) = (tree.waiting, tree.clash, tree.ready)
        if let said = tree.note { note = said }
        guard ready || !tree.lists.isEmpty else { return base }
        let known = Dictionary(base.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var next = [Shelf](), seen = Set(tree.gone)
        states = [:]
        for entry in tree.lists {
            seen.insert(entry.id)
            states[entry.id] = entry.state
            if let name = entry.name {
                if entry.stale || members[entry.id] == nil { members[entry.id] = read(entry.id) }
                next.append(Shelf(id: entry.id, name: name.isEmpty ? "  " : name, parent: entry.parent, order: entry.order + 1, kind: 4,
                                  ids: members[entry.id] ?? [], unavailable: false))
            } else if let shelf = known[entry.id] {
                next.append(shelf.order == entry.order + 1 ? shelf : Shelf(id: shelf.id, name: shelf.name, parent: shelf.parent, order: entry.order + 1,
                                                                         kind: shelf.kind, ids: shelf.ids, unavailable: shelf.unavailable))
            }
        }
        next += base.filter { !seen.contains($0.id) }
        shelves = Dictionary(next.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return next
    }
    private func read(_ id: String) -> [String] {
        var id = id, size = 0
        guard let found = id.withUTF8({ smartMembers(store, $0.baseAddress, $0.count, &size) }) else { return [] }
        return UnsafeBufferPointer(start: found, count: size).map { tracks[Int($0)] }
    }
}

@MainActor enum SmartSheet {
    static var id: String?, parent: String?, start: SmartDraft?, note = ""
    static var left = [String: SmartDraft]()
    static var title: String { id == nil ? Panel.smart.rawValue : "Edit intelligent playlist" }
}

extension Library {
    func smartEdit(_ id: String?, in parent: String? = nil, from start: SmartDraft? = nil) {
        (SmartSheet.id, SmartSheet.parent, SmartSheet.start) = (id, parent, start)
        panel = .smart
    }

    func smartFromName(_ name: String) {
        smartEdit(nil, from: SmartDraft(name: name))
    }

    @discardableResult func smartChange(_ request: [String: Any]) -> Bool {
        do { try smart.act(request) } catch {
            message = error.localizedDescription
            return false
        }
        pushStep(smart: true)
        showSmart()
        return true
    }

    func smartSave(_ draft: SmartDraft, id: String?, parent: String?) throws {
        var request: [String: Any] = ["do": "save", "draft": SmartStore.plain(draft)]
        request["id"] = id
        request["parent"] = parent
        let saved: String = try smart.ask(request)
        pushStep(smart: true)
        showSmart()
        if id == nil {
            if let parent { opened.insert(parent) }
            choose(saved)
        }
    }

    func smartDelete(_ shelf: Shelf) {
        if smartChange(["do": "delete", "id": shelf.id]) { hint("“\(shelf.name)” deleted. ⌘Z undoes it.") }
    }

    func smartCopy(_ shelf: Shelf) {
        do {
            let copy: String = try smart.ask(["do": "copy", "id": shelf.id])
            pushStep(smart: true)
            showSmart()
            choose(copy)
        } catch { message = error.localizedDescription }
    }

    func smartUndo(redo: Bool = false) -> Bool {
        guard let done: Bool = try? smart.ask(["do": redo ? "redo" : "undo"]), done else { return false }
        if redo { pushStep(smart: true) }
        showSmart()
        return true
    }
}

struct SmartFolderMenu: ViewModifier {
    let lib: Library, folder: String?

    func body(content: Content) -> some View {
        content.contextMenu {
            Button("New intelligent playlist…") { lib.smartEdit(nil, in: folder) }
            if let folder, let shelf = lib.lists.first(where: { $0.id == folder }) { CompareButton(lib: lib, shelf: shelf) }
        }
    }
}

struct SmartMenu: ViewModifier {
    let lib: Library, shelf: Shelf
    @State private var asking = false

    private var folders: [(id: String, name: String)] {
        func inside(_ parent: String, _ path: String, _ depth: Int) -> [(id: String, name: String)] {
            depth > 9 ? [] : lib.shelved.filter { $0.parent == parent && $0.kind == 1 }.flatMap { folder in
                [(folder.id, path + folder.name)] + inside(folder.id, path + folder.name + " / ", depth + 1)
            }
        }
        return [("root", "Top level")] + inside("root", "", 0)
    }

    func body(content: Content) -> some View {
        let beside = lib.shelved.filter { $0.parent == shelf.parent }
        content
            .contextMenu {
                Button("Edit rules…") { lib.smartEdit(shelf.id) }
                Button("Rename…") {
                    PlaylistDraft.renamed = shelf
                    lib.panel = .create
                }
                Button("Duplicate") { lib.smartCopy(shelf) }
                Menu("Move to") {
                    ForEach(folders, id: \.id) { folder in
                        Button(folder.name) {
                            if lib.smartChange(["do": "move", "id": shelf.id, "parent": folder.id]), folder.id != "root" { lib.opened.insert(folder.id) }
                        }.disabled(folder.id == shelf.parent)
                    }
                }
                Button("Move up") { lib.smartChange(["do": "shift", "id": shelf.id, "by": -1]) }.disabled(beside.first?.id == shelf.id)
                Button("Move down") { lib.smartChange(["do": "shift", "id": shelf.id, "by": 1]) }.disabled(beside.last?.id == shelf.id)
                Divider()
                Button("New playlist from these…") {
                    PlaylistDraft.ids = shelf.ids
                    lib.panel = .create
                }.disabled(shelf.ids.isEmpty)
                Button(PlayingOrder.name) { lib.orderList(shelf.id) }.disabled(shelf.ids.count < 2)
                Button("Export to USB…") {
                    UsbModel.wanted = shelf.id
                    lib.choose(shelf.id)
                    lib.panel = .export
                }.disabled(shelf.ids.isEmpty)
                SaveListButton(lib: lib, shelf: shelf)
                CompareButton(lib: lib, shelf: shelf)
                PrepareStems(lib: lib, ids: shelf.ids)
                Divider()
                Button("Delete…") { asking = true }
            }
            .alert("Delete “\(shelf.name)”?", isPresented: $asking) {
                Button("Cancel", role: .cancel) {}
                Button("Delete", role: .destructive) { lib.smartDelete(shelf) }
            } message: {
                Text((lib.smart.states[shelf.id] == "new" ? "" : "Rekordbox keeps it until you publish. ") + "The tracks stay in your library.")
            }
    }
}

struct SmartMark: View {
    let state: String?

    var body: some View {
        if state == "both" {
            Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.warning)
                .accessibilityLabel("Changed here and in Rekordbox").help("Changed here and in Rekordbox")
        } else if state == "new" || state == "changed" {
            Circle().fill(Theme.tertiary).frame(width: 5, height: 5).accessibilityElement().accessibilityLabel("Not in Rekordbox yet").help("Not in Rekordbox yet")
        }
    }
}

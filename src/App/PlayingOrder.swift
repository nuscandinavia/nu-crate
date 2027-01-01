import Combine
import SwiftUI
import StudioKit

private struct FlowSongs {
    var place: UnsafePointer<UInt32>?
    var bpm: UnsafePointer<Double>?
    var text: UnsafePointer<UInt8>?
    var ends: UnsafePointer<UInt32>?
    var count = 0
    var chosen: UnsafePointer<UInt32>?
    var chosenCount = 0
    var first = 0
}

@_silgen_name("nu_studio_flow_flag")
private func flowFlag() -> OpaquePointer
@_silgen_name("nu_studio_flow_stop")
private func flowStop(_ flag: OpaquePointer, _ free: Bool)
@_silgen_name("nu_studio_flow_order")
private func flowOrder(_ pool: OpaquePointer, _ songs: UnsafePointer<FlowSongs>, _ flag: OpaquePointer, _ out: UnsafeMutablePointer<UInt32>) -> Bool
@_silgen_name("nu_studio_orders_open")
private func ordersOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ saves: Bool) -> OpaquePointer
@_silgen_name("nu_studio_orders_ask")
private func ordersAsk(_ all: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_studio_orders_close")
private func ordersClose(_ all: OpaquePointer)

final class FlowStop: @unchecked Sendable {
    fileprivate let flag = flowFlag()
    func stop() { flowStop(flag, false) }
    deinit { flowStop(flag, true) }
}

extension MatchPool {
    func order(_ ids: [String], _ songs: [Song?], first: Int? = nil, chosen: [Int] = [], _ stop: FlowStop) -> [Int]? {
        var text = [UInt8](), ends = [UInt32](), found = [UInt32](repeating: 0, count: ids.count)
        for song in songs {
            for part in [song?.artist ?? "", song?.title ?? ""] {
                text.append(contentsOf: part.utf8)
                ends.append(UInt32(text.count))
            }
        }
        let places = ids.map { place[$0].map(UInt32.init) ?? .max }, bpm = songs.map { $0?.bpm ?? 0 }, spots = chosen.map(UInt32.init)
        let done = places.withUnsafeBufferPointer { places in bpm.withUnsafeBufferPointer { bpm in text.withUnsafeBufferPointer { text in
            ends.withUnsafeBufferPointer { ends in spots.withUnsafeBufferPointer { spots in found.withUnsafeMutableBufferPointer { found in
                guard let out = found.baseAddress else { return true }
                var songs = FlowSongs(place: places.baseAddress, bpm: bpm.baseAddress, text: text.baseAddress, ends: ends.baseAddress, count: ids.count,
                                      chosen: spots.baseAddress, chosenCount: spots.count, first: first ?? .max)
                return flowOrder(kernel, &songs, stop.flag, out)
            } } }
        } } }
        return done ? found.map(Int.init) : nil
    }
}

final class ListOrders: @unchecked Sendable {
    struct Back: Decodable { let done: Bool, list: String?, own: Bool?, order: [Int]? }
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String? }
    private struct State: Decodable { let lists: [String], note: String? }
    private let store: OpaquePointer, lock = NSLock()
    private(set) var note: String?

    init(_ folder: URL, saves: Bool) {
        var path = folder.path
        store = path.withUTF8 { ordersOpen($0.baseAddress, $0.count, saves) }
    }
    deinit { ordersClose(store) }

    private func send(_ request: [String: Any]) throws -> Data {
        let request = try JSONSerialization.data(withJSONObject: request)
        return lock.withLock {
            var size = 0
            let found = request.withUnsafeBytes { ordersAsk(store, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
            return found.map { Data(bytes: $0, count: size) } ?? Data()
        }
    }
    func ask<T: Decodable>(_ request: [String: Any]) throws -> T {
        let reply = try JSONDecoder().decode(Reply<T>.self, from: send(request))
        guard let answer = reply.ok else { throw SmartFault(errorDescription: reply.error ?? "The order could not be saved.") }
        return answer
    }
    func act(_ request: [String: Any]) { _ = try? send(request) }

    func raw(_ source: LibrarySource) -> [String: [String]] {
        guard let state: State = try? ask(["do": "state"]) else { return [:] }
        note = state.note
        let lists = Set(state.lists)
        return lists.isEmpty ? [:] : Dictionary(source.lists.filter { lists.contains($0.id) }.map { ($0.id, $0.ids) }, uniquingKeysWith: { a, _ in a })
    }
    func place(_ source: LibrarySource, fresh: Bool) -> [String: [Int]] {
        let lists = raw(source)
        return lists.isEmpty && !fresh ? [:] : (try? ask(["do": "place", "fresh": fresh, "lists": lists])) ?? [:]
    }
    func plan(_ source: LibrarySource) throws -> Data {
        let reply = try send(["do": "plan", "lists": raw(source)])
        guard let plan = (try JSONSerialization.jsonObject(with: reply) as? [String: Any])?["ok"] else { throw CocoaError(.coderInvalidValue) }
        return try JSONSerialization.data(withJSONObject: plan)
    }
    func lay(_ ids: [String], like wanted: [String]) -> [Int] {
        (try? ask(["do": "lay", "ids": ids, "wanted": wanted])) ?? Array(ids.indices)
    }
}

@MainActor final class PlayingOrder: ObservableObject {
    static let name = "Playing order"
    struct Preview {
        let folder: String, chosen: Set<Int>
        fileprivate(set) var ids: [String], order: [Int]
        fileprivate let energy: [String: Double], sort: String, reversed: Bool, primary: BrowserEntry?
        var line: [Double?] { order.map { energy[ids[$0]] } }
        var tracks: [String] { order.map { ids[$0] } }
        var copy: [String] { order.filter { chosen.isEmpty || chosen.contains($0) }.map { ids[$0] } }
    }

    @Published private(set) var preview: Preview?
    @Published private(set) var waits = false
    private var stop: FlowStop?, naming: AnyCancellable?
    var busy: Bool { stop != nil }

    static func title(_ lib: Library) -> String {
        let picked = lib.selection.rows.count
        return picked > 1 && picked < size(lib) ? "\(name) for \(trackCount(picked))" : name
    }
    static func size(_ lib: Library) -> Int { lib.content(lib.folder).reduce(0) { $0 + (lib.tracks[$1] != nil || lib.past.song($1) != nil ? 1 : 0) } }

    func start(_ lib: Library, first: BrowserEntry? = nil, chosen: [BrowserEntry] = []) {
        cancel(lib)
        let folder = lib.folder, ids = lib.content(folder), tracks = lib.tracks, songs = ids.map { tracks[$0] }
        guard ids.count > 1 else { return }
        let spots = chosen.count > 1 && chosen.count < Self.size(lib) ? chosen.map(\.position).filter(ids.indices.contains).sorted() : []
        let first = first.map(\.position), stop = FlowStop(), file = SoundProfiles.shared.file, sets = EarlierSets.shared.sets
        let all = lib.allIDs, facts = lib.catalog.facts, texts = lib.mytags.texts
        self.stop = stop
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in if self?.stop === stop { self?.waits = true } }
        Task { [weak self, weak lib] in
            let found = await Task.detached(priority: .userInitiated) { () -> ([Int], [String: Double])? in
                guard let pool = MatchPool(all, tracks, sets: sets, file: file, tags: { texts[$0] ?? facts[$0]?.tags }),
                      let order = pool.order(ids, songs, first: first, chosen: spots, stop) else { return nil }
                let energy = ids.compactMap { id in pool.energy(id).map { (id, Double($0) / 20) } }
                return (order, Dictionary(energy, uniquingKeysWith: { a, _ in a }))
            }.value
            guard let self, let lib, self.stop === stop else { return }
            (self.stop, self.waits) = (nil, false)
            guard let (order, energy) = found, lib.folder == folder else { return }
            guard order.map({ ids[$0] }) != ids else { return lib.hint("These tracks are already in playing order.") }
            show(Preview(folder: folder, chosen: Set(spots), ids: ids, order: order, energy: energy, sort: lib.sort, reversed: lib.reversed, primary: lib.selectedEntry), in: lib)
        }
    }

    private func show(_ next: Preview, in lib: Library) {
        preview = next
        (lib.sort, lib.reversed) = ("Order", false)
        lib.replay()
        if next.chosen.isEmpty, let top = lib.entries.first { lib.select(top) }
    }

    func shown(_ folder: String, _ ids: [String], _ orders: ListOrders) -> [Int]? {
        guard var now = preview else { return nil }
        guard now.folder == folder else { preview = nil; return nil }
        if now.ids != ids {
            guard now.chosen.isEmpty else { preview = nil; return nil }
            now.order = orders.lay(ids, like: now.tracks)
            now.ids = ids
            preview = now
        }
        return now.order
    }

    private func leave(_ lib: Library) -> Preview? {
        stop?.stop()
        (stop, waits) = (nil, false)
        guard let old = preview else { return nil }
        preview = nil
        (lib.sort, lib.reversed) = (old.sort, old.reversed)
        return old
    }

    @discardableResult func cancel(_ lib: Library) -> Bool {
        guard preview != nil || busy else { return false }
        if let old = leave(lib) {
            lib.replay()
            if old.chosen.isEmpty, let primary = old.primary { lib.select(primary) }
        }
        return true
    }

    func close(_ lib: Library) -> Bool { leave(lib) != nil }

    func saves(_ lib: Library) -> Bool {
        guard let folder = preview?.folder else { return false }
        return folder == TagStore.folder || lib.custom.contains { $0.id == folder } || lib.whole.lists.contains { $0.id == folder && $0.kind == 0 && !$0.unavailable }
    }

    func save(_ lib: Library) {
        guard saves(lib), let old = preview else { return }
        preview = nil
        if !lib.reorder(old.folder, old.ids, old.order) {
            preview = old
            lib.replay()
        }
    }

    func copy(_ lib: Library) {
        guard let old = preview else { return }
        PlaylistDraft.given = "\(lib.headline) order"
        PlaylistDraft.ids = old.copy.filter { lib.tracks[$0] != nil }
        lib.panel = .create
        naming = lib.$panel.first { $0 != .create }.sink { [weak self] _ in PlaylistDraft.given = nil; self?.naming = nil }
    }

    func made(_ id: String, in lib: Library) -> Bool {
        guard naming != nil else { return false }
        lib.choose(id)
        return true
    }
}

// Keep the source occurrences separate from the unique song IDs sent to
// decks and other playlists. Arrays share their storage until a view changes.
struct PlaylistDrag {
    let folder: String
    let ids: [String]
    let entries: [BrowserEntry]
    let rows: IndexSet
}

extension Library {
    var manualOrder: Bool {
        panel == nil && sort == "Order" && !reversed && playingOrder.preview == nil && !playingOrder.busy
    }

    var editablePlaylist: Bool {
        guard !paged, let shelf, shelf.kind == 0, !shelf.unavailable else { return false }
        return custom.contains { $0.id == folder } || whole.lists.contains { $0.id == folder && $0.kind == 0 && !$0.unavailable }
    }

    func playlistDrag(from row: Int) -> PlaylistDrag? {
        guard manualOrder, editablePlaylist, entries.indices.contains(row) else { return nil }
        let rows = selection.rows.contains(row) ? selection.rows : IndexSet(integer: row)
        return PlaylistDrag(folder: folder, ids: content(folder), entries: entries, rows: rows)
    }

    func movePlaylistRows(_ drag: PlaylistDrag, to gap: Int) -> Bool {
        guard folder == drag.folder, manualOrder, editablePlaylist, entries == drag.entries,
              content(folder) == drag.ids else { return false }
        do {
            let order: [Int] = try removals.orders.ask(["do": "move", "ids": drag.ids, "visible": entries.map(\.position),
                                                        "rows": Array(drag.rows), "gap": gap])
            if order.isEmpty { return true }
            if selection.rows != drag.rows { reselect(drag.rows.map { entries[$0] }) }
            return reorder(folder, drag.ids, order)
        } catch { message = error.localizedDescription; return false }
    }

    func orderList(_ id: String) {
        choose(id)
        playingOrder.start(self)
    }

    func orderShown() {
        playingOrder.start(self, chosen: picked)
    }

    func joinOrder(_ list: Shelf, _ tracks: [String], at: Int, row: Int) {
        guard cut.orders[list.id] != nil else { return }
        let shown = cut.shown(list)
        var request: [String: Any] = ["do": "join", "list": list.id, "ids": list.ids, "at": at, "tracks": tracks]
        if row > 0, shown.indices.contains(row - 1) { request["after"] = shown[row - 1] }
        let _: Bool? = try? removals.orders.ask(request)
    }

    fileprivate func reorder(_ folder: String, _ ids: [String], _ order: [Int]) -> Bool {
        let shift = RemovalShift(folder: folder, turn: order), next = order.map { ids[$0] }, name = headline
        if folder == TagStore.folder {
            guard editTags(.order, next) > 0 else { return false }
        } else if let at = custom.firstIndex(where: { $0.id == folder }) {
            let kept = ([selectedEntry].compactMap { $0 } + picked)
            var lists = custom
            lists[at].ids = next
            guard persist(lists) else { return false }
            if let step: UInt64 = try? removals.orders.ask(["do": "set", "own": true, "list": folder, "ids": ids, "order": order]) { pushOrder(step) }
            let moved = shift.follow(kept)
            reselect(kept.compactMap { moved[$0] })
        } else {
            guard let list = whole.lists.first(where: { $0.id == folder }) else { return false }
            let shown = cut.shown(list), hidden = Set(list.ids.indices).subtracting(shown)
            guard shown.count == order.count else { return false }
            var after = [Int: [Int]](), last = -1
            for spot in list.ids.indices { if hidden.contains(spot) { after[last, default: []].append(spot) } else { last = spot } }
            let raw = (after[-1] ?? []) + order.flatMap { [shown[$0]] + (after[shown[$0]] ?? []) }
            do {
                let step: UInt64 = try removals.orders.ask(["do": "set", "list": folder, "ids": list.ids, "order": raw])
                pushOrder(step)
            } catch { message = error.localizedDescription; return false }
            replace(shift)
        }
        hint("“\(name)” has a new order. ⌘Z undoes it.")
        return true
    }

    func undoOrder(_ step: UInt64?) -> Bool {
        let back: ListOrders.Back
        do {
            var request: [String: Any] = ["do": "undo", "own": Dictionary(custom.map { ($0.id, $0.ids) }, uniquingKeysWith: { a, _ in a }), "lists": removals.orders.raw(whole)]
            request["step"] = step
            back = try removals.orders.ask(request)
        } catch { message = error.localizedDescription; return true }
        guard back.done, let id = back.list, let order = back.order else { return false }
        if back.own == true {
            var lists = custom
            guard let at = lists.firstIndex(where: { $0.id == id }) else { return false }
            let kept = folder == id ? [selectedEntry].compactMap { $0 } + picked : []
            lists[at].ids = order.map { custom[at].ids[$0] }
            guard persist(lists) else { return true }
            let moved = RemovalShift(folder: id, turn: order).follow(kept)
            if !kept.isEmpty { reselect(kept.compactMap { moved[$0] }) }
        } else if let list = whole.lists.first(where: { $0.id == id }) {
            let old = Dictionary(uniqueKeysWithValues: cut.shown(list).enumerated().map { ($1, $0) })
            replace(RemovalShift(folder: id, turn: removals.place(whole, fresh: false).shown(list).compactMap { old[$0] }))
        }
        hint("“\(lists.first { $0.id == id }?.name ?? "The playlist")” has its earlier order again.")
        return true
    }
}

struct PlayingOrderStrip: View {
    let lib: Library
    @ObservedObject var model: PlayingOrder
    let shown: Int

    var body: some View {
        if let preview = model.preview {
            strip {
                if let count = count(preview) {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) { name; amount(count) }
                        amount(count)
                    }.layoutPriority(1)
                } else { name }
                EnergyLine(values: preview.line).frame(minWidth: 0, maxWidth: 260).frame(height: 20).layoutPriority(-1)
                Spacer(minLength: 0)
                Button { model.cancel(lib) } label: { Text("Cancel").fixedSize().outline() }
                let saves = model.saves(lib)
                Button { model.copy(lib) } label: { Text("New playlist").fixedSize().outline(!saves) }
                if saves { Button { model.save(lib) } label: { Text("Save").fixedSize().outline(true) } }
            }
        } else if model.waits {
            strip {
                name
                Text("Finding the best order…").font(.system(size: 13)).foregroundStyle(Theme.secondary).fixedSize()
                Spacer(minLength: 0)
                Button { model.cancel(lib) } label: { Text("Cancel").fixedSize().outline() }
            }
        }
    }

    private var name: some View { Text(PlayingOrder.name).font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.ink).fixedSize() }

    private func amount(_ count: String) -> some View {
        Text(count).font(.system(size: 13).monospacedDigit()).foregroundStyle(Theme.secondary).fixedSize()
    }

    private func count(_ preview: PlayingOrder.Preview) -> String? {
        if !preview.chosen.isEmpty { return "\(preview.chosen.count.formatted()) selected tracks" }
        let all = PlayingOrder.size(lib)
        return shown < all ? "All \(trackCount(all)), \(shown.formatted()) shown" : nil
    }

    private func strip(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 12, content: content).font(.system(size: 13, weight: .medium)).padding(.horizontal, 19).frame(height: 50)
            Rule()
        }
    }
}

struct EnergyLine: View {
    let values: [Double?]

    var body: some View {
        Canvas { area, size in
            let known = values.enumerated().compactMap { n, value in value.map { (n, $0) } }
            guard known.count > 2, size.width > 60, let low = known.map(\.1).min(), let high = known.map(\.1).max() else { return }
            let steps = min(known.count, Int(size.width / 3)), span = max(high - low, 2), middle = (high + low) / 2
            var line = Path()
            for step in 0..<steps {
                let part = known[step * known.count / steps..<(step + 1) * known.count / steps]
                let value = part.reduce(0) { $0 + $1.1 } / Double(part.count), at = part.reduce(0) { $0 + Double($1.0) } / Double(part.count)
                let point = CGPoint(x: at / Double(values.count - 1) * (size.width - 2) + 1, y: size.height / 2 - (value - middle) / span * (size.height - 4))
                if step == 0 { line.move(to: point) } else { line.addLine(to: point) }
            }
            area.stroke(line, with: .color(Theme.tertiary), style: StrokeStyle(lineWidth: 1.25, lineCap: .round, lineJoin: .round))
        }.help("Energy from the first to the last track").accessibilityHidden(true)
    }
}

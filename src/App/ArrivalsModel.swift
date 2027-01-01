import AppKit
import StudioKit

@_silgen_name("nu_arrive_open")
private func arriveOpen(_ folder: UnsafePointer<UInt8>?, _ length: Int, _ tool: UnsafePointer<UInt8>?, _ count: Int) -> OpaquePointer?
@_silgen_name("nu_arrive_ask")
private func arriveAsk(_ engine: OpaquePointer, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_arrive_close")
private func arriveClose(_ engine: OpaquePointer)
@_silgen_name("nu_arrive_listen")
private func arriveListen(_ folders: UnsafePointer<UInt8>?, _ length: Int, _ tell: @convention(c) (UnsafeMutableRawPointer?) -> Void, _ context: UnsafeMutableRawPointer?) -> OpaquePointer?
@_silgen_name("nu_arrive_deaf")
private func arriveDeaf(_ ear: OpaquePointer)
@_silgen_name("nu_upkeep_facts")
private func arriveFacts(_ path: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct ArrivalRules: Codable, Equatable, Sendable {
    struct Folder: Codable, Equatable, Sendable { var path: String; var since = 0.0 }
    enum Turn: String, Codable, CaseIterable, Sendable { case off, aiff }
    enum List: String, Codable, CaseIterable, Sendable { case off, new, month, genre }
    static let templates = ["{artist} - {title}", "{genre}/{artist} - {title}", "{month}/{artist} - {title}"]
    var on = false
    var folders = [Folder]()
    var tidy = false
    var home = ""
    var template = templates[0]
    var turn = Turn.off
    var list = List.new
    var plain: Bool?
    var clear = false
    var cues = true
}

struct ArrivalRow: Decodable, Equatable, Sendable, Identifiable {
    struct Twin: Decodable, Equatable, Sendable { let id: String; let of: UInt64?; let better, gone: Bool; let was: String }
    let key, batch: UInt64
    let id, why, name, path, group, title, artist: String
    let seconds: Double
    let low, kind, kbps: Int
    let sure: Bool
    let twin: Twin?
    let pack, swap: Bool
}

struct ArrivalState: Decodable, Equatable, Sendable {
    struct Busy: Decodable, Equatable, Sendable { var done = 0, total = 0, pending = 0 }
    var rules = ArrivalRules()
    var waiting = [ArrivalRow](), fresh = [ArrivalRow](), low = [ArrivalRow]()
    var doubt = [String](), cloud = [String](), away = [String](), shut = [String]()
    var hold: [String]?
    var note: String?
    var blocked = false
    var busy = Busy()
}

private struct ArrivalTurn: Decodable, Sendable {
    struct Ready: Decodable, Sendable {
        struct List: Decodable, Sendable { let new: Bool?, month, genre: String? }
        let key, batch, step: UInt64
        let id, path: String
        let swap: String?
        let list: List?
    }
    struct Bin: Decodable, Sendable { let key: UInt64; let path: String }
    let wait: Double?
    let needs: String?
    let ready: [Ready]?
    let bin: [Bin]?
    let busy: ArrivalState.Busy?
}

private final class ArrivalLine: @unchecked Sendable {
    private struct Reply<T: Decodable>: Decodable { let ok: T?, error: String? }
    struct Nothing: Decodable, Sendable { init(from decoder: Decoder) {} }
    struct Bins: Decodable, Sendable { let bin: [ArrivalTurn.Bin]? }
    private let queue = DispatchQueue(label: "nucrate.arrivals.work", qos: .utility)
    private var engine: OpaquePointer?

    init(_ folder: URL, _ tool: URL) {
        queue.async { [self] in
            var folder = folder.path, tool = tool.path
            engine = folder.withUTF8 { folder in tool.withUTF8 { arriveOpen(folder.baseAddress, folder.count, $0.baseAddress, $0.count) } }
        }
    }
    deinit { if let engine { arriveClose(engine) } }

    func raw(_ request: [String: Any]) async -> Data? {
        guard let bytes = try? JSONSerialization.data(withJSONObject: request) else { return nil }
        return await withCheckedContinuation { done in
            queue.async { [self] in
                let found = engine.flatMap { engine in
                    bytes.withUnsafeBytes { raw in kernelAnswer { arriveAsk(engine, raw.bindMemory(to: UInt8.self).baseAddress, raw.count, $0) } }
                }
                done.resume(returning: found)
            }
        }
    }
    func ask<T: Decodable & Sendable>(_ request: [String: Any]) async -> T? {
        await raw(request).flatMap(Self.read)
    }
    static func read<T: Decodable>(_ found: Data) -> T? { try? JSONDecoder().decode(Reply<T>.self, from: found).ok }
    func tell(_ request: [String: Any]) async { let _: Nothing? = await ask(request) }
}

@MainActor final class Arrivals: ObservableObject {
    static let shared = Arrivals()
    nonisolated(unsafe) static var shown = true
    static var trash: @Sendable (URL) -> URL? = { Removals.trash($0) }
    static var downloads = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads").path
    static var music = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music/IMPORT").path

    @Published private(set) var state = ArrivalState()
    @Published private(set) var ready = false
    @Published var listing = false
    private weak var lib: Library?
    private var line: ArrivalLine?
    private var ear: OpaquePointer?
    private var heard = [String]()
    private var turning = false, again = false, timer: Timer?
    private var arrived = Set<String>(), pushed = Set<UInt64>(), swaps = [UInt64: Upkeep]()
    private(set) var turns = 0

    func doubted(_ song: Song, in lib: Library) -> Bool {
        !doubt.isEmpty && doubt.contains(song.id) && lib.original[song.id].map { $0.title == song.title && $0.artist == song.artist } ?? true
    }
    private var doubt = Set<String>()
    var adding: Bool { state.busy.total > state.busy.done }
    var troubles: [ArrivalTrouble] { ArrivalTrouble.sort(state) { lib?.tracks[$0] } }

    func start(_ lib: Library, tool: URL = studioHelper("Export/target/release/nu-studio-export")) {
        guard Self.shown, lib.added.saves, line == nil else { return }
        self.lib = lib
        line = ArrivalLine(lib.data, tool)
        Task {
            await look()
            await settle()
            ready = true
            turn()
        }
    }
    func stop() {
        timer?.invalidate()
        if let ear { arriveDeaf(ear) }
        (ear, heard, line, timer, lib) = (nil, [], nil, nil, nil)
        (state, ready, turning, again) = (ArrivalState(), false, false, false)
        (arrived, pushed, swaps, doubt) = ([], [], [:], [])
    }

    private func look() async {
        guard let line, let next: ArrivalState = await line.ask(["do": "state"]) else { return }
        take(next)
    }
    private func take(_ next: ArrivalState) {
        let new = Set(next.doubt)
        if new != doubt {
            doubt = new
            lib?.objectWillChange.send()
        }
        if next != state { state = next }
        listen()
    }
    private func listen() {
        let wanted = state.rules.on ? state.rules.folders.map(\.path) : []
        guard wanted != heard else { return }
        if let ear { arriveDeaf(ear) }
        heard = wanted
        var text = wanted.joined(separator: "\0")
        ear = wanted.isEmpty ? nil : text.withUTF8 { arriveListen($0.baseAddress, $0.count, { _ in DispatchQueue.main.async { MainActor.assumeIsolated { Arrivals.shared.turn() } } }, nil) }
    }

    func set(_ change: (inout ArrivalRules) -> Void) {
        var rules = state.rules
        change(&rules)
        guard rules != state.rules else { return }
        state.rules = rules
        Task {
            await keep(rules)
            turn()
        }
    }
    private func keep(_ rules: ArrivalRules) async {
        state.rules = rules
        guard let line, let data = try? JSONEncoder().encode(rules), let plain = try? JSONSerialization.jsonObject(with: data) else { return }
        if let next: ArrivalState = await line.ask(["do": "rules", "rules": plain]) { take(next) }
    }
    func settle(_ songs: [String]? = nil) async {
        struct Home: Decodable, Sendable { let path: String? }
        guard let line, let lib, state.rules.home.isEmpty else { return }
        let all = songs ?? lib.tracks.values.map(\.path)
        guard !all.isEmpty else { return }
        let some = stride(from: 0, to: all.count, by: max(1, all.count / 5_000)).map { all[$0] }
        let found: Home? = await line.ask(["do": "home", "paths": some])
        guard state.rules.home.isEmpty else { return }
        var rules = state.rules
        (rules.home, rules.tidy) = (found?.path.map { $0 + "/IMPORT" } ?? Self.music, true)
        await keep(rules)
    }
    func turnOn(_ on: Bool) {
        set { rules in
            rules.on = on
            if on, rules.folders.isEmpty { rules.folders = [.init(path: Self.downloads)] }
            if on, rules.home.isEmpty { (rules.home, rules.tidy) = (Self.music, true) }
        }
    }

    func turn() {
        guard let line, let lib else { return }
        guard !turning else { return again = true }
        turning = true
        timer?.invalidate()
        Task {
            var wait: Double?
            repeat {
                again = false
                turns += 1
                let tags = FileTags.on
                guard let raw = await line.raw(["do": "turn", "tags": tags]), let reply: ArrivalTurn = ArrivalLine.read(raw) else { break }
                if let busy = reply.busy, busy != state.busy { state.busy = busy }
                if reply.needs == "library" {
                    nonisolated(unsafe) let request: [String: Any] = ["do": "library", "songs": Self.songs(lib)]
                    await line.tell(request)
                }
                if let ready = reply.ready, !ready.isEmpty { await add(ready, raw, lib, line) }
                if let bin = reply.bin, !bin.isEmpty { await clear(bin, line) }
                wait = reply.wait
            } while wait == 0 || again
            turning = false
            await look()
            guard let wait, self.line != nil else { return }
            let timer = Timer(timeInterval: wait, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.turn() } }
            timer.tolerance = wait * 0.2
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
    }

    private static func songs(_ lib: Library) -> [[Any]] {
        (Array(lib.tracks.values) + lib.aside.values).map { [$0.id, $0.path, $0.title, $0.artist, $0.duration, $0.anlz] }
    }

    private func clear(_ list: [ArrivalTurn.Bin], _ line: ArrivalLine) async {
        let trash = Self.trash
        let done = await Task.detached(priority: .utility) { list.compactMap { one in trash(URL(fileURLWithPath: one.path)).map { (one.key, $0.path) } } }.value
        if !done.isEmpty { await line.tell(["do": "binned", "list": done.map { [$0.0, $0.1] as [Any] }]) }
    }

    private func add(_ ready: [ArrivalTurn.Ready], _ raw: Data, _ lib: Library, _ line: ArrivalLine) async {
        for one in ready { if let id = one.swap { swap(one.key, id, one.path, lib) } }
        let songs = ready.filter { $0.swap == nil }
        let plain = ((try? JSONSerialization.jsonObject(with: raw) as? [String: Any])?["ok"] as? [String: Any])?["ready"] as? [[String: Any]]
        let rows = (plain ?? []).filter { !($0["swap"] is String) }.compactMap { $0["fresh"] as? [String: Any] }
        guard !songs.isEmpty, rows.count == songs.count else { return }
        let step = lib.take(songs.map { (id: $0.id, list: ArrivalList($0.list?.new, $0.list?.month, $0.list?.genre)) }, rows, into: songs[0].step)
        guard let step else { return await line.tell(["do": "refused", "keys": songs.map(\.key)]) }
        if pushed.insert(step).inserted { lib.pushAdded(step) }
        arrived.formUnion(songs.map(\.id))
        await line.tell(["do": "in", "keys": songs.map(\.key), "step": step])
    }

    func quiet(_ list: [Revision]) -> Bool {
        !arrived.isEmpty && !list.isEmpty && list.allSatisfy { arrived.contains($0.original.id) && $0.original.hot.isEmpty && $0.original.memory.isEmpty }
    }
    func cues(_ ids: [String]) -> [String] { state.rules.cues ? ids.filter(arrived.contains) : [] }

    func takeBack(_ step: UInt64, _ songs: [String]) {
        guard let line else { return }
        pushed.remove(step)
        arrived.subtract(songs)
        Task {
            if let back: ArrivalLine.Bins = await line.ask(["do": "back", "step": step, "songs": songs]), let bin = back.bin, !bin.isEmpty { await clear(bin, line) }
            await look()
        }
    }

    private func swap(_ key: UInt64, _ id: String, _ path: String, _ lib: Library) {
        guard swaps[key] == nil else { return }
        var name = path
        let found = name.withUTF8 { path in kernelAnswer { arriveFacts(path.baseAddress, path.count, $0) } }
        guard lib.tracks[id] != nil, let facts = found.flatMap({ try? JSONDecoder().decode(UpkeepReport.Facts.self, from: $0) }) else { return done(key, false) }
        let work = Self.upkeep(lib)
        swaps[key] = work
        work.relink([(.init(id: id, options: []), .init(path: path, why: "", fits: true, sure: false, facts: facts))])
        Task {
            while work.busy { try? await Task.sleep(for: .milliseconds(100)) }
            guard work.undoable else { return done(key, false) }
            lib.pushArrival(key)
            done(key, true)
        }
    }
    static var upkeep: (Library) -> Upkeep = { Upkeep($0) }
    private func done(_ key: UInt64, _ good: Bool) {
        if !good { swaps[key] = nil }
        guard let line else { return }
        Task {
            if let back: ArrivalLine.Bins = await line.ask(["do": "swapped", "key": key, "done": good]), let bin = back.bin, !bin.isEmpty { await clear(bin, line) }
            await look()
        }
    }
    func unswap(_ key: UInt64) -> Bool {
        guard let work = swaps[key], work.undo() else { return false }
        Task {
            while work.busy { try? await Task.sleep(for: .milliseconds(100)) }
            if work.undoable { lib?.pushArrival(key) } else { done(key, false) }
        }
        return true
    }

    func seen() {
        guard !state.fresh.isEmpty, let line, let lib else { return }
        let ids = state.fresh.map(\.id).filter { lib.tracks[$0] != nil && !lib.cut.songs.contains($0) }
        state.fresh = []
        Task { await line.tell(["do": "seen"]) }
        guard !ids.isEmpty else { return }
        lib.choose("all")
        lib.query = ""
        lib.playFilter = "All"
        lib.selectTracks(ids)
    }
    func act(_ act: ArrivalTrouble.Act, _ keys: [UInt64]) {
        guard let line else { return }
        switch act {
        case .show:
            let paths = (state.waiting + state.low).filter { keys.contains($0.key) }.map(\.path)
            NSWorkspace.shared.activateFileViewerSelecting(paths.prefix(60).map { URL(fileURLWithPath: $0) })
        case .fetch: for path in state.cloud { try? FileManager.default.startDownloadingUbiquitousItem(at: URL(fileURLWithPath: path)) }
        case .allow: if let page = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders") { NSWorkspace.shared.open(page) }
        case .hide, .again, .swap:
            Task {
                if act == .swap { for key in keys { await line.tell(["do": "swap", "key": key]) } } else { await line.tell(["do": act == .hide ? "hide" : "again", "keys": keys]) }
                await look()
                if act != .hide { turn() }
            }
        }
    }
}

struct ArrivalList: Hashable {
    enum Kind: Hashable { case off, new, month(String), genre(String) }
    let kind: Kind
    init(_ new: Bool?, _ month: String?, _ genre: String?) {
        kind = new == true ? .new : month.map(Kind.month) ?? genre.flatMap { $0.isEmpty ? nil : .genre($0) } ?? .off
    }
    var name: String {
        switch kind {
        case .off: return ""
        case .new: return "New"
        case .genre(let name): return name
        case .month(let month):
            let parts = month.split(separator: "-").compactMap { Int($0) }
            let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
            return parts.count == 2 && (1...12).contains(parts[1]) ? "\(names[parts[1] - 1]) \(parts[0])" : month
        }
    }
    private static func bare(_ text: String) -> String { text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil).filter { $0.isLetter || $0.isNumber } }
    func fits(_ shelf: Shelf) -> Bool {
        guard shelf.kind == 0, !shelf.unavailable else { return false }
        return Self.bare(shelf.name) == Self.bare(name)
    }
}

extension Library {
    fileprivate func take(_ songs: [(id: String, list: ArrivalList)], _ rows: [[String: Any]], into step: UInt64) -> UInt64? {
        var lists = custom, own = [[String: Any]](), puts = [[String: Any]](), made = [String](), joins = [(Shelf, [String], Int, Int)]()
        var groups = [(ArrivalList, [String])]()
        for song in songs where song.list.kind != .off {
            if let at = groups.firstIndex(where: { $0.0 == song.list }) { groups[at].1.append(song.id) } else { groups.append((song.list, [song.id])) }
        }
        for (list, ids) in groups {
            if let at = lists.firstIndex(where: list.fits) {
                let present = Set(lists[at].ids), new = ids.filter { !present.contains($0) }
                guard !new.isEmpty else { continue }
                lists[at].ids += new
                own.append(["list": lists[at].id, "tracks": new])
            } else if let shelf = self.lists.first(where: list.fits), let full = whole.lists.first(where: { $0.id == shelf.id }) {
                let present = Set(full.ids), new = ids.filter { !present.contains($0) }
                guard !new.isEmpty else { continue }
                puts.append(["list": full.id, "ids": full.ids, "at": full.ids.count, "tracks": new])
                joins.append((full, new, full.ids.count, cut.shown(full).count))
            } else {
                let shelf = Shelf(id: UUID().uuidString, name: list.name, parent: "root", order: 0, kind: 0, ids: ids, unavailable: false)
                lists.insert(shelf, at: 0)
                made.append(shelf.id)
                own.append(["list": shelf.id, "tracks": ids])
            }
        }
        let result: UInt64
        do { result = try added.ask(["do": "drop", "songs": rows, "puts": puts, "own": own, "made": made, "into": step]) } catch {
            message = error.localizedDescription
            return nil
        }
        for (list, tracks, at, row) in joins { joinOrder(list, tracks, at: at, row: row) }
        relayer(still: true)
        if !own.isEmpty { persist(lists) }
        AddedScans.shared.start(self)
        return result
    }
}

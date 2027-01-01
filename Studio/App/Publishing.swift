import AppKit
import StudioKit

@_silgen_name("nu_publish_plan")
private func publishPlan(_ input: UnsafePointer<UInt8>, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_publish_list")
private func publishList(_ id: UnsafePointer<UInt8>?, _ length: Int) -> UInt32
@_silgen_name("nu_journal_release")
private func planRelease(_ data: UnsafeMutablePointer<UInt8>, _ size: Int)

func publishListID(_ id: String) -> UInt32 {
    var id = id
    return id.withUTF8 { publishList($0.baseAddress, $0.count) }
}

struct PublishPlan: Decodable, Equatable {
    struct Track: Decodable, Identifiable, Equatable { let id: String, groups: [String], careful: String? }
    struct Skipped: Decodable, Equatable { let id, set: String?, groups: [String]?, reason: String }
    struct Blocked: Decodable, Equatable { let id: String, groups: [String], reason: String }
    struct List: Decodable, Identifiable, Equatable {
        struct Was: Decodable, Equatable { let name: String, ids: [String] }
        let id, name: String, kind: Int, ids: [String], was: Was?, gone: Int
    }
    var tracks = [Track](), blocked = [Blocked](), lists = [List]()

    static func after(_ song: Song, _ edited: Song, _ groups: [String]) -> Song {
        var next = song
        for name in groups { EditGroup(rawValue: name)?.copy(edited, to: &next) }
        return next
    }
}

struct PublishRequest: Encodable, @unchecked Sendable {
    let history: [Revision], bases: [Song], custom, shelves: [Shelf], keys: [String: Int], fresh: [String], table: String
    var only: [String]?, home: String?

    @MainActor init(_ lib: Library, only: [String]? = nil, added: AddedStore.Plan = .init()) {
        let out = lib.unplanned(added)
        history = out.isEmpty ? lib.history : lib.history.filter { !out.contains($0.original.id) }
        bases = Set(history.map(\.original.id)).compactMap { lib.original[$0] }
        var cut = lib.cut
        if only?.contains(Removals.songsRow) == false { cut.songs = [] }
        if only?.contains(Removals.listsRow) == false { (cut.spots, cut.orders) = ([:], [:]) }
        let known = { !out.contains($0) && (cut == lib.cut ? lib.original[$0] != nil : lib.whole.places[$0] != nil && !cut.songs.contains($0)) }
        custom = lib.custom.map { shelf in
            guard !shelf.ids.allSatisfy(known) else { return shelf }
            var shelf = shelf
            shelf.ids = shelf.ids.filter(known)
            return shelf
        }
        shelves = lib.added.lists.isEmpty ? cut == lib.cut ? lib.catalog.lists : lib.whole.lists.map(cut.trimmed) : lib.placed(added).lists.map(cut.trimmed)
        self.only = only
        let joining = Set(added.songs)
        fresh = Array(Set(added.raw["songs"].flatMap { $0 as? [[String: Any]] }?.compactMap { ($0["song"] as? [String: Any])?["key"] as? String } ?? []))
        let named = !joining.isEmpty || history.contains { $0.original.key != $0.proposed.key }
        keys = named ? lib.catalog.tracks.reduce(into: [:]) { if !$1.key.isEmpty, !joining.contains($1.id) { $0[$1.key, default: 0] += 1 } } : [:]
        table = lib.data.appendingPathComponent("smart.json").path
    }

    func write(_ lists: Data?, removed: Data? = nil, order: Data? = nil, covers: [String: Any]? = nil, tags: [String: Any]? = nil, sets: [[String: Any]]? = nil, added: [String: Any]? = nil, to file: URL) -> Bool {
        guard var data = plan() else { return false }
        if lists != nil || removed != nil || order != nil || covers != nil || tags != nil || sets != nil || added != nil {
            guard var whole = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return false }
            whole["covers"] = covers
            whole["tags"] = tags
            whole["sets"] = sets
            whole["added"] = added
            if let names = whole.removeValue(forKey: "keys") as? [String: String], !names.isEmpty { Self.rename(&whole, names) }
            for (key, part) in [("smart", lists), ("removed", removed), ("order", order)] {
                guard let part else { continue }
                guard let part = try? JSONSerialization.jsonObject(with: part) else { return false }
                whole[key] = part
            }
            guard let joined = try? JSONSerialization.data(withJSONObject: whole) else { return false }
            data = joined
        }
        return (try? data.write(to: file, options: .atomic)) != nil
    }

    private static func rename(_ plan: inout [String: Any], _ names: [String: String]) {
        guard var part = plan["added"] as? [String: Any], var songs = part["songs"] as? [[String: Any]] else { return }
        var joining = Set<String>()
        for at in songs.indices {
            guard var song = songs[at]["song"] as? [String: Any], let id = song["id"] as? String else { continue }
            joining.insert(id)
            if let key = song["key"] as? String, let name = names[key] { song["key"] = name }
            songs[at]["song"] = song
        }
        part["songs"] = songs
        plan["added"] = part
        plan["tracks"] = (plan["tracks"] as? [[String: Any]])?.map { track in
            guard joining.contains(track["id"] as? String ?? ""), var write = track["write"] as? [String: Any], var pair = write["key"] as? [Any], let was = pair.first as? String, let name = names[was] else { return track }
            pair[0] = name
            write["key"] = pair
            return track.merging(["write": write]) { $1 }
        }
    }

    func plan() -> Data? {
        guard let input = try? JSONEncoder().encode(self) else { return nil }
        var size = 0
        guard let found = input.withUnsafeBytes({ publishPlan($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &size) }) else { return nil }
        return Data(bytesNoCopy: found, count: size, deallocator: .custom { _, _ in planRelease(found, size) })
    }
}

extension Library {
    func twinned() -> Set<String> {
        guard !custom.isEmpty else { return [] }
        let theirs = Dictionary(catalog.lists.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return Set(custom.compactMap { shelf in
            guard let twin = theirs[String(publishListID(shelf.id))] else { return nil }
            return twin.name == shelf.name && twin.kind == shelf.kind && twin.ids == shelf.ids.filter { original[$0] != nil } ? twin.id : nil
        })
    }
}

@MainActor final class Publishing: ObservableObject {
    struct Tool: Sendable {
        let program: URL, start: [String], place: URL?, backups: URL
        var library: URL { place ?? LibraryRefresh.home }
        var places: [String] { ["--library", library.path, "--backups", backups.path] }
        init(program: URL, start: [String], library: URL? = nil, backups: URL) { (self.program, self.start, place, self.backups) = (program, start, library, backups) }
        static var live: Tool {
            Tool(program: LibraryBridge.tracks.tool, start: LibraryBridge.tracks.words, backups: Edition.backups)
        }
    }
    struct Last: Decodable, Equatable { let backup: String, date: Double, tracks, lists: Int, tags, sets: Int? }
    enum Phase: Equatable {
        case idle, running(String, Double), done(Int, Int), failed(String), restored
        var busy: Bool { if case .running = self { true } else { false } }
    }
    private struct Event: Decodable { let event: String, stage, reason: String?, part: Double?, tracks, lists, tags: Int?, again: Bool?, images: [String: String]?, made: [[String: String]]?, skipped: [PublishPlan.Skipped]? }
    private struct Pending: Decodable { let library: String, backup: String?, notes: [Turns.Note]? }
    private struct Notes: Decodable { let notes: [Turns.Note] }
    struct Refusal: Error { let reason: String }
    private static let returned = ".library-restored.json"

    static var shared = Publishing(CommandLine.arguments.contains("--preview") ? nil : .live)
    @Published private(set) var phase = Phase.idle
    @Published private(set) var skipped = [PublishPlan.Skipped]()
    private(set) var tagged = 0
    @Published private(set) var plan: PublishPlan?
    @Published private(set) var smart = [SmartChange]()
    @Published private(set) var covers = CoverSend()
    @Published private(set) var sets = SetSend()
    @Published private(set) var added = AddedStore.Plan()
    private(set) var bare = AddedStore.Plan()
    @Published private(set) var last: Last?
    private(set) var played = 0
    @Published private(set) var cut = false
    @Published private(set) var halted: String?
    @Published private(set) var open = false
    @Published private(set) var helper = false
    @Published private(set) var settling = false
    @Published private var picked = [String: Bool]()
    private var leftOut = [String: Bool?]()
    let tool: Tool?
    private let rekordbox: () -> Bool, agents: () -> [NSRunningApplication]
    var held: Bool { open || helper }
    private var wanted = 0, lead = 0.0, watch = [NSObjectProtocol]()
    var hands = AddedScans.shared.hands, scanner = AddedScans.shared.tool

    init(_ tool: Tool?, rekordbox: @escaping () -> Bool = Publishing.rekordboxOpen, agents: @escaping () -> [NSRunningApplication] = Publishing.helpers) {
        (self.tool, self.rekordbox, self.agents) = (tool, rekordbox, agents)
        for name in [NSWorkspace.didLaunchApplicationNotification, NSWorkspace.didTerminateApplicationNotification] {
            watch.append(NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.look() }
            })
        }
        look()
    }

    nonisolated static func rekordboxOpen() -> Bool {
        NSWorkspace.shared.runningApplications.contains { $0.bundleIdentifier == "com.pioneerdj.rekordboxdj" && !$0.isTerminated }
    }

    nonisolated static func helpers() -> [NSRunningApplication] {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.electron.rekordboxagent").filter { !$0.isTerminated }
    }
    func quitHelper() {
        for agent in agents() { agent.terminate() }
        Task { try? await Task.sleep(for: .seconds(1)); look() }
    }

    func look() {
        let now = rekordbox(), behind = !now && tool != nil && !agents().isEmpty
        if open != now { open = now }
        if helper != behind { helper = behind }
        guard tool != nil, !phase.busy else { return }
        let found: Last? = read(".publish-last.json"), pending: Pending? = read(".publish-pending.json")
        if last != found { last = found }
        if cut != (pending != nil) { cut = pending != nil }
        let back = pending.flatMap { $0.notes == nil ? nil : $0.backup.map { ($0 as NSString).lastPathComponent } }
        if halted != back { halted = back }
    }
    private func read<T: Decodable>(_ name: String) -> T? {
        (tool.flatMap { try? Data(contentsOf: $0.backups.appendingPathComponent(name)) }).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
    }
    @discardableResult func settle(_ lib: Library) -> Turns.Note? {
        guard let tool, lib.saves, let found: Notes = read(Self.returned) else { return nil }
        for note in found.notes { Turns.back(lib, note) }
        try? FileManager.default.removeItem(at: tool.backups.appendingPathComponent(Self.returned))
        return found.notes.last
    }

    func enter(_ lib: Library) {
        if !phase.busy, !settling { (phase, skipped) = (.idle, []) }
        picked = [:]
        leftOut = [:]
        look()
        compare(lib)
    }

    func compare(_ lib: Library) {
        guard !phase.busy, !settling else { return }
        wanted += 1
        smart = lib.smart.changes()
        added = (try? lib.added.plan(lib.plain, songs: true, hidden: lib.cut.songs)) ?? .init()
        bare = added.lists.isEmpty ? added : (try? lib.added.plan(lib.plain, songs: false, hidden: lib.cut.songs)) ?? .init()
        let out = lib.unplanned(added)
        covers = (lib.covers?.unsent(in: lib) ?? CoverSend()).without(out)
        sets = SetSend(sets: lib.past.unsent).without(out)
        let run = wanted, request = PublishRequest(lib, added: added)
        Task {
            let next = await Task.detached(priority: .userInitiated) {
                request.plan().flatMap { try? JSONDecoder().decode(PublishPlan.self, from: $0) }
            }.value
            guard run == wanted else { return }
            plan = next ?? PublishPlan()
        }
    }

    func chosen(_ track: PublishPlan.Track, _ doubts: Set<String>) -> Bool { picked[track.id] ?? (track.careful == nil && !doubts.contains(track.id)) }
    func chosen(_ list: PublishPlan.List) -> Bool { picked[list.id] ?? (list.gone == 0) }
    func chosen(_ list: SmartChange) -> Bool { list.state != "both" && picked[list.id] ?? true }
    func chosen(_ row: String) -> Bool { picked[row] ?? (row != MyTags.said) }
    var moved: Bool { !leftOut.isEmpty || plan?.tracks.contains { picked[$0.id] != nil } == true }
    func pick(_ id: String, _ on: Bool) { choose { $0[id] = on } }
    func leaveAll() {
        choose { picks in
            leftOut = [:]
            for track in plan?.tracks ?? [] {
                leftOut.updateValue(picks[track.id], forKey: track.id)
                picks[track.id] = false
            }
        }
    }
    func putBack() {
        choose { picks in
            if leftOut.isEmpty {
                plan?.tracks.forEach { picks[$0.id] = nil }
            } else {
                for (id, old) in leftOut { picks[id] = old }
                leftOut = [:]
            }
        }
    }
    private func choose(_ change: (inout [String: Bool]) -> Void) {
        guard !phase.busy, !settling else { return }
        change(&picked)
        phase = .idle
    }

    func publish(_ lib: Library, _ ids: [String]) {
        look()
        guard !phase.busy, !open, !cut, !ids.isEmpty else { return }
        settle(lib)
        if tool?.place == nil {
            RekordboxHome.look()
            guard LibraryRefresh.shared?.swapped != true else {
                phase = .failed("Rekordbox uses another library now. NU CRATE reads it first, then you can publish.")
                return freshen(lib)
            }
        }
        (phase, skipped, lead) = (.running("Preparing", 0), [], 0)
        let lists = smart.map(\.id).filter(ids.contains), rules: Data?, removed: RemovalRequest?, fresh: AddedStore.Plan, order: Data?
        do {
            rules = lists.isEmpty ? nil : try lib.smart.plan(lists)
            fresh = try lib.added.plan(lib.plain, songs: ids.contains(AddedStore.songsRow), puts: ids.contains(Removals.listsRow), hidden: lib.cut.songs)
            removed = try lib.removals.request(lib.placed(fresh), songs: ids.contains(Removals.songsRow), cuts: ids.contains(Removals.listsRow))
            order = ids.contains(Removals.listsRow) && !lib.cut.orders.isEmpty ? try lib.removals.orders.plan(lib.placed(fresh)) : nil
        } catch {
            phase = .failed(error.localizedDescription)
            return
        }
        let out = lib.unplanned(fresh)
        let art = (ids.contains(CoverSend.row) ? covers : CoverSend(folder: covers.folder)).without(out)
        nonisolated(unsafe) let tags = ids.contains(MyTags.row) || ids.contains(MyTags.said) ? lib.tagRequest(without: out, own: ids.contains(MyTags.row), said: ids.contains(MyTags.said)) : nil
        let heard = ids.contains(SetSend.row) ? sets.without(out) : SetSend()
        nonisolated(unsafe) let parcels = heard.plan
        var asked = PublishRequest(lib, only: ids, added: fresh)
        if tool?.place == nil { asked.home = NSHomeDirectory() }
        let request = asked, room = AddedStore.Plan.room(), file = FileManager.default.temporaryDirectory.appendingPathComponent("nu-publish-\(UUID().uuidString).json")
        Task {
            let ready = await Task.detached(priority: .userInitiated) { request.write(rules, removed: removed?.data, order: order, covers: art.plan, tags: tags, sets: parcels, added: fresh.ready(in: room), to: file) }.value
            let grids = await ready ? analyze(file) : nil
            if ready { await run(["write", "--plan", file.path], lib, lists, removed, art, tags != nil, heard, fresh, order != nil) } else { phase = .failed("The changes could not be compared. Rekordbox is unchanged.") }
            for left in [file, room, grids].compactMap({ $0 }) { try? FileManager.default.removeItem(at: left) }
        }
    }

    func restore(_ lib: Library) {
        look()
        guard !phase.busy, !open, cut || last != nil else { return }
        (phase, skipped, lead) = (.running("Restoring the backup", 0.5), [], 0)
        Task { await run(["restore"], lib) }
    }

    private func analyze(_ file: URL) async -> URL? {
        guard let bare = PublishFiles.bare(file), !bare.isEmpty else { return nil }
        lead = 0.4
        phase = .running("Reading the audio", 0)
        let room = FileManager.default.temporaryDirectory.appendingPathComponent("nu-grids-\(UUID().uuidString)")
        let made = await PublishFiles.make(bare, in: room, scanner, hands) { [weak self] part in self?.phase = .running("Reading the audio", part * 0.4) }
        PublishFiles.fill(file, bare, made)
        return room
    }

    func goBack(_ lib: Library, to name: String) async -> Result<Turns.Note?, Refusal> {
        look()
        guard !phase.busy, !settling else { return .failure(.init(reason: "Wait until the other work with Rekordbox is done.")) }
        guard !open else { return .failure(.init(reason: "")) }
        guard let tool, FileManager.default.isExecutableFile(atPath: tool.program.path) else { return .failure(.init(reason: Edition.missing)) }
        settle(lib)
        phase = .running("Checking the backup", 0.04)
        var done = false, reason: String?, wrote = false
        let stages = ["check": ("Checking the backup", 0.08), "backup": ("Backing up the library as it is now", 0.4), "write": ("Restoring the library", 0.6)]
        try? await ReviewTool.lines(tool.program, ["restore", "--backup", name] + tool.places, nil) { [weak self] line in
            guard let self, let event = try? JSONDecoder().decode(Event.self, from: line) else { return }
            switch event.event {
            case "stage":
                guard let stage = stages[event.stage ?? ""] else { return }
                wrote = wrote || event.stage == "write"
                phase = .running(stage.0, stage.1)
            case "back": done = true
            case "refused", "failed": reason = event.reason
            default: break
            }
        }
        phase = .idle
        look()
        let note = settle(lib)
        done = done || note?.to == name
        lib.showSmart()
        lib.showMyTags()
        if done || LibraryRefresh.shared?.outdated == true { settling = LibraryRefresh.shared != nil; Task { await follow(lib) } } else { compare(lib) }
        if done { return .success(note) }
        return .failure(.init(reason: halted == nil ? reason ?? (wrote ? LibraryBridge.interrupted : "The backup could not be checked. Nothing was restored.") : ""))
    }

    private func run(_ words: [String], _ lib: Library, _ lists: [String] = [], _ removed: RemovalRequest? = nil, _ art: CoverSend = CoverSend(), _ tags: Bool = false, _ heard: SetSend = SetSend(), _ fresh: AddedStore.Plan = .init(), _ order: Bool = false) async {
        played = 0
        guard let tool, FileManager.default.isExecutableFile(atPath: tool.program.path) else {
            phase = .failed(Edition.missing)
            return
        }
        let was = last?.backup
        var end: Phase?, start = 0.0, span = 0.0, seen = words.first == "restore" ? [(name: "stage", stage: String?("write"))] : []
        let words = tool.start + words + tool.places
        let stages = ["rehearse": ("Testing on a copy", 0.02, 0.43), "backup": ("Making a backup", 0.45, 0.05), "write": ("Writing to Rekordbox", 0.5, 0.48)]
        try? await ReviewTool.lines(tool.program, words, nil) { [weak self] line in
            guard let self, let event = try? JSONDecoder().decode(Event.self, from: line) else { return }
            if event.event != "part" { seen.append((event.event, event.stage)) }
            switch event.event {
            case "stage":
                guard let stage = stages[event.stage ?? ""] else { return }
                (start, span) = (stage.1, stage.2)
                phase = .running(stage.0, lead + (1 - lead) * start)
            case "part":
                if case .running(let name, _) = phase { phase = .running(name, lead + (1 - lead) * (start + span * min(1, max(0, event.part ?? 0)))) }
            case "done":
                end = .done(event.tracks ?? 0, event.lists ?? 0)
                tagged = event.tags ?? 0
                skipped = event.skipped ?? []
                let late = passed(["added"]), send = art.without(late.union(passed(["cover"]))), stay = passed(["removed"])
                let now: Last? = read(".publish-last.json"), turn = now.flatMap { $0.backup == was ? nil : Turns.begin(lib, $0.backup) } ?? ""
                if tags { lib.mytags.store.act(["do": "sent", "without": Array(late.union(passed(["tags"]))), "turn": turn]) }
                if let made = event.made, !made.isEmpty {
                    played = made.count
                    lib.past.published(heard.sets, made, turn)
                }
                if end != .done(0, 0) || !send.songs.isEmpty { lib.covers?.published(send, event.images ?? [:], turn) }
                if end != .done(0, 0) || tagged > 0 {
                    try? lib.smart.act(["do": "sent", "ids": lists, "turn": turn])
                    lib.removals.act(["do": "sent", "songs": removed?.songs.map(\.id).filter { !stay.contains($0) } ?? [], "lists": removed?.lists.map(\.id) ?? [], "turn": turn])
                    lib.added.act(["do": "sent", "songs": fresh.songs.filter { !late.contains($0) }, "lists": fresh.lists.map(\.id), "turn": turn])
                    if order { lib.removals.orders.act(["do": "sent", "turn": turn]) }
                }
            case "undone":
                end = .restored
                if event.again == true {
                    lib.unpublished()
                    if let was { Turns.undone(lib, was) }
                }
            case "refused": end = .failed(event.reason ?? "Rekordbox could not be changed.")
            case "failed": end = .failed(LibraryBridge.failure(seen, event.reason))
            default: break
            }
        }
        phase = end ?? .failed(LibraryBridge.failure(seen))
        look()
        settle(lib)
        lib.showSmart()
        lib.showMyTags()
        if cut { phase = .idle }
        switch phase {
        case .done, .restored: await follow(lib)
        default: if LibraryRefresh.shared?.outdated == true { await follow(lib) } else { compare(lib) }
        }
    }

    private func passed(_ groups: Set<String>) -> Set<String> { Set(skipped.filter { !groups.isDisjoint(with: $0.groups ?? []) }.compactMap(\.id)) }

    func freshen(_ lib: Library) {
        guard !phase.busy, !settling, !cut, !open, LibraryRefresh.shared?.outdated == true, !lib.units.contains(where: \.playing) else { return }
        settling = true
        Task { await follow(lib) }
    }

    private func follow(_ lib: Library) async {
        guard let refresh = LibraryRefresh.shared else { return compare(lib) }
        settling = true
        let count = lib.refresh.count, runs = refresh.runs
        var left = 120
        while left > 0, lib.refresh.count == count, refresh.running || refresh.runs - runs < 3 {
            if !lib.units.contains(where: \.playing) {
                if left % 5 == 0, refresh.outdated { refresh.check(asked: true) }
                left -= 1
            }
            try? await Task.sleep(for: .seconds(1))
        }
        settling = false
        compare(lib)
    }
}

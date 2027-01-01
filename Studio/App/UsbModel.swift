import AppKit
import Combine
import SwiftUI
import StudioKit

// A checked row always means "send this playlist". Reading a device never
// selects a computer row or initiates a write. Folder membership is computed
// from leaves because some older RB folders carry stale track links.
struct ManagerTree {
    struct Row: Identifiable {
        let item: Shelf
        let ancestors: [String]
        let path: [String]
        let selectable: Set<String>
        var id: String { item.id }
        var folder: Bool { item.kind == 1 }
        var name: String { item.name.trimmingCharacters(in: .whitespaces).isEmpty ? "Separator" : item.name }
        var caption: String { path.dropLast().joined(separator: "  /  ") }
    }
    var rows: [Row] = []
    var folders: Set<String> = []
    var leaves = 0
    var omitted = 0

    init(_ input: [Shelf] = []) {
        let grouped = Dictionary(grouping: input, by: \.parent)
        var seen: Set<String> = ["root"]
        func visit(_ parent: String, _ ancestors: [String], _ names: [String]) -> Set<String> {
            guard ancestors.count < 64 else { return [] }
            var all = Set<String>()
            for item in (grouped[parent] ?? []).sorted(by: { $0.order < $1.order }) {
                guard seen.insert(item.id).inserted else { continue }
                let path = names + [item.name]
                let index = rows.count
                rows.append(Row(item:item, ancestors:ancestors, path:path, selectable:[]))
                let ids: Set<String>
                if item.kind == 1 {
                    folders.insert(item.id)
                    ids = visit(item.id, ancestors + [item.id], path)
                } else {
                    leaves += 1
                    ids = [item.id]
                }
                guard !item.unavailable else { continue }
                all.formUnion(ids)
                rows[index] = Row(item:item, ancestors:ancestors, path:path, selectable:ids)
            }
            return all
        }
        _ = visit("root", [], [])
        omitted = input.count - rows.count
    }

    // A search matches any path component. Show enough context to distinguish
    // identical names in different folders and never tick filtered-out leaves.
    func visible(_ filter: String, expanded: Set<String>, only: Set<String>?) -> [Row] {
        let search = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        let flat = !search.isEmpty || only != nil
        return rows.filter { row in
            if flat {
                guard !row.folder, only?.contains(row.id) ?? true else { return false }
                return search.isEmpty || row.path.contains(where: { $0.localizedCaseInsensitiveContains(search) })
            }
            return row.ancestors.allSatisfy(expanded.contains)
        }
    }

    func export(_ selection: Set<String>) -> [Shelf] {
        rows.compactMap { row in
            guard !row.selectable.isDisjoint(with: selection) else { return nil }
            var item = row.item
            if row.folder { item.ids = [] }
            return item
        }
    }
}

struct ManagerPlan {
    let tree: ManagerTree
    let songs: [String]
    init(_ shelves: [Shelf] = []) {
        tree = ManagerTree(shelves)
        var seen = Set<String>()
        songs = shelves.filter { $0.kind != 1 }.flatMap(\.ids).filter { seen.insert($0).inserted }
    }
}

struct ManagerDiff {
    struct Difference {
        let badge: String
        let hint: String
        var differs: Bool { badge != "Same" }
    }
    var mac: [String:Difference] = [:]
    var usb: [String:Difference] = [:]
    static func apart(_ mac: Int, _ usb: Int) -> String {
        [mac > 0 ? trackCount(mac) + " only on this Mac" : nil, usb > 0 ? (mac > 0 ? usb.formatted() : trackCount(usb)) + " only on the USB" : nil].compactMap { $0 }.joined(separator: " · ")
    }
    init(_ lhs: ManagerTree, _ rhs: ManagerTree) {
        // Compare only unambiguous paths. IDs from a foreign library do not
        // establish audio identity, regardless of matching track counts.
        let left = Dictionary(grouping: lhs.rows.filter { !$0.folder }, by: \.path)
        let right = Dictionary(grouping: rhs.rows.filter { !$0.folder }, by: \.path)
        for path in Set(left.keys).union(right.keys) {
            let a = left[path] ?? [], b = right[path] ?? []
            let d: Difference
            if a.isEmpty || b.isEmpty {
                d = Difference(badge: "Only here", hint: "Not in the other library")
            } else if a.count != 1 || b.count != 1 {
                d = Difference(badge: "Ambiguous", hint: "Several playlists have this name")
            } else {
                let x = a[0].item.ids, y = b[0].item.ids
                if a[0].item.unavailable || b[0].item.unavailable || y.contains(where: { $0.hasPrefix("device:") }) {
                    d = Difference(badge: "Unverified", hint: "Some tracks cannot be compared")
                } else if x == y {
                    d = Difference(badge: "Same", hint: "Same tracks in the same order. Audio and cues are not compared.")
                } else {
                    var counts = [String:Int]()
                    for id in x { counts[id, default:0] += 1 }
                    for id in y { counts[id, default:0] -= 1 }
                    let macOnly = counts.values.filter { $0 > 0 }.reduce(0,+)
                    let usbOnly = -counts.values.filter { $0 < 0 }.reduce(0,+)
                    if macOnly + usbOnly == 0 {
                        d = Difference(badge:"Reordered", hint:"Same tracks in another order")
                    } else {
                        d = Difference(badge:"Different", hint:Self.apart(macOnly,usbOnly))
                    }
                }
            }
            for l in a { mac[l.id] = d }
            for r in b { usb[r.id] = d }
        }
    }
}

struct ManagerDestination {
    struct Catalog: Decodable {
        let name, format: String
        let tracks: Int
        let lists: [Shelf]
        let warnings: [String]
    }
    let url: URL
    let library: Catalog
    let tree: ManagerTree
    let probe: DeviceInfo?
    let blocked: String?
    let free: Int64
    var blank: Bool { library.format == "Empty" }
    var writable: Bool { blank && blocked == nil }
    var name: String { probe?.name ?? url.lastPathComponent }
    var label: String {
        if blank {
            guard blocked == nil else { return "Read only" }
            let kind = probe == nil ? "Empty folder" : probe?.filesystem == "exfat" ? "Blank exFAT USB" : "Blank FAT32 USB"
            return "\(kind)   ·   \(free.formatted(.byteCount(style:.file))) free"
        }
        if library.format == UsbKeep.fresh { return "\(library.format)   ·   \(free.formatted(.byteCount(style:.file))) free" }
        return "\(inside)   ·   \(library.format)"
    }
    var inside: String { "\(count(tree.leaves, "playlist"))   ·   \(count(library.tracks, "track"))" }
    static func inspect(_ root: URL) throws -> ManagerDestination {
        let raw = try ExportTool.run(["--list",root.path])
        let catalog = try JSONDecoder().decode(Catalog.self, from:raw)
        let tree = ManagerTree(catalog.lists)
        var probe: DeviceInfo?
        var blocked: String?
        if catalog.format == "Empty" {
            if !catalog.lists.isEmpty || catalog.tracks != 0 || !catalog.warnings.isEmpty {
                blocked = "Cannot confirm the destination is empty."
            } else if root.path.hasPrefix("/Volumes/") {
                do {
                    probe = try JSONDecoder().decode(DeviceInfo.self, from:ExportTool.run(["--probe",root.path]))
                } catch { blocked = error.localizedDescription }
            }
        }
        let free = probe.map { Int64(clamping:$0.freeBytes) } ?? UsbVolume.room(root)
        return ManagerDestination(url:root, library:catalog, tree:tree, probe:probe, blocked:blocked, free:free)
    }
}

func count(_ n: Int, _ name: String) -> String { "\(n.formatted()) \(name)\(n == 1 ? "" : "s")" }

struct UsbVolume: Identifiable {
    let url: URL
    let name: String
    let free: Int64
    var id: URL { url }
    static func real(_ url: URL) -> URL {
        let path = try? url.resourceValues(forKeys: [.canonicalPathKey]).canonicalPath
        return URL(fileURLWithPath: path ?? url.path, isDirectory: true)
    }
    static func room(_ url: URL) -> Int64 {
        let keys: Set<URLResourceKey> = [.volumeAvailableCapacityKey, .volumeAvailableCapacityForImportantUsageKey]
        let found = try? url.resourceValues(forKeys: keys)
        return max(found?.volumeAvailableCapacityForImportantUsage ?? 0, Int64(found?.volumeAvailableCapacity ?? 0))
    }
    static func mounted() -> [UsbVolume] {
        let keys: [URLResourceKey] = [.volumeNameKey, .volumeIsInternalKey, .volumeIsRemovableKey, .volumeIsReadOnlyKey, .volumeIsLocalKey]
        return (FileManager.default.mountedVolumeURLs(includingResourceValuesForKeys: keys, options: .skipHiddenVolumes) ?? []).compactMap { url in
            guard url.path.hasPrefix("/Volumes/"), let info = try? url.resourceValues(forKeys: Set(keys)),
                  info.volumeIsInternal != true, info.volumeIsRemovable == true, info.volumeIsReadOnly != true, info.volumeIsLocal == true else { return nil }
            return UsbVolume(url: url, name: info.volumeName ?? url.lastPathComponent, free: room(url))
        }
    }
}

enum UsbProblem: String, CaseIterable, Identifiable {
    case missing, audio, grid, cues, duplicate, limited, waiting, bare
    var id: String { rawValue }
    var blocks: Bool { ![.limited, .waiting, .bare].contains(self) }
    func text(_ n: Int) -> String {
        let tracks = count(n, "track")
        let one = n == 1
        switch self {
        case .missing: return "\(tracks) missing on this Mac"
        case .audio: return "\(tracks) with unreadable audio"
        case .grid: return "\(tracks) without a usable grid"
        case .cues: return "\(tracks) with cues that do not fit"
        case .duplicate: return one ? "1 file used by two tracks" : "\(n.formatted()) files used by two tracks"
        case .limited: return "\(tracks) for newer players only"
        case .waiting: return "\(tracks) with new cues to review"
        case .bare: return "\(tracks) without cues"
        }
    }
}

@MainActor final class UsbProgress: ObservableObject {
    @Published var step = ExportProgress()
    @Published var stopping = false
}

@MainActor final class UsbModel: ObservableObject {
    enum Phase: Equatable { case idle, running, done(ejected: Bool), failed, formatting }
    nonisolated static let view = "studio.usb.view"
    nonisolated static let track = "studio.usb.track"
    static var wanted: String?
    static var sent = [String](), withheld = [String]()
    private static let reserve: Int64 = 64 * 1024 * 1024
    private static let remembered = "studio.usb.playlists"
    let lib: Library
    let progress = UsbProgress()
    let shelf: Shelf?
    let single: Shelf?
    let asked: Set<String>
    let sent, withheld: [String]
    private let quick: Bool
    let library: ManagerTree
    private let shown: ManagerTree
    var local: ManagerTree { sync.tree ?? shown }
    @Published var sync = UsbSync()
    var seeing: ExportLine?
    var grouped = false, meeting = false
    var heed: ((Bool) -> Void)?
    @Published private(set) var plan = ManagerPlan()
    @Published var destination: ManagerDestination?
    @Published var diff: ManagerDiff?
    @Published var selected: Set<String> { didSet { if selected != oldValue { status = ""; if selected.symmetricDifference(oldValue) != [Self.track] { remember() }; choose() } } }
    @Published var leftOut = Set<String>() { didSet { if leftOut != oldValue { choose() } } }
    var menus: DeviceMenus { get { lib.stick.menus } set { lib.stick.menus = newValue } }
    var player: PlayerSetup { get { lib.stick.player } set { lib.stick.player = newValue } }
    private var follows = Set<AnyCancellable>()
    @Published var volumes = [UsbVolume]()
    @Published var drives = [UsbDrive]()
    @Published private(set) var format: FormatModel?
    @Published var location: URL?
    @Published var reading = false
    @Published var status = ""
    @Published var phase = Phase.idle
    @Published private(set) var receipt: ExportReceipt?
    var mark: UInt64 = 0
    @Published private(set) var problems = [UsbProblem: [Readiness.Item]]()
    @Published private(set) var needed: Int64 = 0
    @Published private(set) var checking = false
    @Published private var checkError: String?
    @Published var openUSB = Set<String>()
    private var queued = false
    private var generation = UUID(), checked = UUID()
    var line: ExportLine?

    init(_ lib: Library, view: Bool) {
        self.lib = lib
        quick = view
        library = ManagerTree(lib.lists.filter { $0.id != "200001" })
        (sent, withheld) = (Self.sent, Self.withheld)
        (Self.sent, Self.withheld) = ([], [])
        let picked = sent.isEmpty ? lib.selectedTracks : sent
        let several = lib.selectedTracks.count > 1 || !sent.isEmpty
        let narrowed = several || !lib.query.isEmpty || lib.sifted || ["session", "tags"].contains(lib.folder)
        if !sent.isEmpty || !lib.rows.isEmpty && (view || narrowed) {
            shelf = Shelf(id: Self.view, name: several ? "\(lib.headline) selection" : lib.headline, parent: "root", order: -1, kind: 0,
                          ids: several ? picked : lib.rows, unavailable: false)
        } else { shelf = nil }
        if !view, sent.isEmpty, withheld.isEmpty, picked.count == 1, let song = lib.tracks[picked[0]] {
            single = Shelf(id: Self.track, name: "Selected track — \(song.title.isEmpty ? song.fileName : song.title)", parent: "root", order: -2, kind: 0, ids: picked, unavailable: false)
        } else { single = nil }
        let extra = [single, shelf].compactMap { $0 }
        shown = extra.isEmpty ? library : ManagerTree(extra + lib.lists.filter { $0.id != "200001" })
        let leaves = Set(library.rows.filter { !$0.folder && !$0.item.unavailable }.map(\.id))
        let kept = lib.previews ? [] : UserDefaults.standard.stringArray(forKey: Self.remembered) ?? []
        let library = library
        asked = Self.wanted.map { id in leaves.intersection(library.rows.first { $0.id == id }?.selectable ?? [id]) } ?? []
        selected = Self.wanted != nil ? asked : (view && shelf != nil ? [Self.view] : leaves.intersection(kept))
        Self.wanted = nil
        lib.stick.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &follows)
        lib.stick.objectWillChange.receive(on: RunLoop.main).sink { [weak self] _ in
            guard let self else { return }
            if self.sync.on { self.foresee() } else { self.check() }
        }.store(in: &follows)
        choose()
    }

    var busy: Bool { phase == .running }
    var folder: Bool { location.map { !$0.path.hasPrefix("/Volumes/") } ?? false }
    var unread: UsbDrive? { location == nil && drives.count == 1 ? drives[0] : nil }
    var formats: String? {
        guard phase == .idle, !reading else { return nil }
        guard let location else { return unread?.node }
        return location.deletingLastPathComponent().path == "/Volumes" ? location.path : nil
    }
    var blockers: Bool { problems.keys.contains { $0.blocks } }
    var space: String? {
        guard let destination, destination.writable, needed > 0, !plan.songs.isEmpty else { return nil }
        func size(_ bytes: Int64) -> String { bytes.formatted(.byteCount(style: .file)) }
        if needed + (folder ? 0 : Self.reserve) > destination.free { return "Needs \(size(needed)). \(destination.name) has \(size(destination.free)) free." }
        guard !folder else { return nil }
        let room = UsbVolume.room(FileManager.default.temporaryDirectory)
        return needed > room ? "Needs \(size(needed)) free on this Mac during export. \(size(room)) is free." : nil
    }
    var ready: Bool {
        !reading && !checking && checkError == nil && needed > 0 && phase == .idle && destination?.writable == true && !plan.songs.isEmpty && !blockers && space == nil &&
            plan.tree.omitted == 0 && plan.tree.leaves == selected.count
    }
    var message: String {
        if !sync.on, !reading, phase == .idle, let checkError { return checkError }
        if !status.isEmpty { return status }
        if reading { return "Reading the USB…" }
        if unread != nil { return "Players cannot read this drive. Format it to use it." }
        if let d = destination {
            let notes = [d.blocked, d.blank ? nil : sync.on ? (closed ? nil : sync.seen?.lists) : "This library is read only. \(sync.problem)", sync.on ? sync.problem : nil]
                + d.library.warnings + [d.tree.omitted > 0 ? d.tree.omitted == 1 ? "1 playlist on it has no folder and is not shown." : "\(d.tree.omitted) playlists on it have no folder and are not shown." : nil]
            let text = notes.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n")
            if !text.isEmpty { return text }
        }
        if !selected.isEmpty && plan.songs.isEmpty { return "The chosen playlists are empty." }
        return ""
    }
    var summary: String {
        if sync.on, !closed { return sync.seen?.line ?? (sync.problem.isEmpty ? "Comparing…" : "Not compared") }
        let n = plan.tree.leaves, m = plan.songs.count
        guard n > 0 else { return "No playlists chosen" }
        let size = needed > 0 && m > 0 && !sync.on ? "   ·   " + needed.formatted(.byteCount(style: .file)) : ""
        let lists = n - (selected.contains(Self.track) ? 1 : 0)
        return (lists > 0 ? count(lists, "playlist") + "   ·   " : "") + count(m, "track") + size
    }

    private func remember() {
        guard !lib.previews, !quick, !grouped, !sync.on else { return }
        UserDefaults.standard.set(selected.subtracting([Self.view, Self.track]).sorted(), forKey: Self.remembered)
    }
    func choose() {
        queued = false
        let lists = local.export(selected)
        plan = ManagerPlan(leftOut.isEmpty ? lists : lists.map { list in
            var list = list
            list.ids.removeAll(where: leftOut.contains)
            return list
        })
        if sync.on { foresee() } else { check() }
        if !meeting { heed?(false) }
    }
    private func check() {
        let id = UUID()
        checked = id
        checkError = nil
        problems = [:]
        needed = 0
        guard !plan.songs.isEmpty else { checking = false; queued = false; return }
        let job = job(for: destination)
        checking = true
        let waiting = Set(Analyses.shared.open.map(\.id))
        let absent = plan.songs.filter { lib.tracks[$0] == nil }
        Task {
            guard checked == id else { return }
            let result = await Task.detached(priority: .userInitiated) {
                let covers = FileManager.default.temporaryDirectory.appendingPathComponent("nu-usb-covers-\(UUID().uuidString)")
                defer { try? FileManager.default.removeItem(at: covers) }
                let full = job.with(UsbKeep.covers(job.tracks, in: covers))
                return try JSONDecoder().decode(Readiness.self, from: ExportTool.run(["--check"], job: full))
            }.result
            guard checked == id else { return }
            let report: Readiness
            do { report = try result.get() }
            catch {
                checkError = "Could not check the export. " + error.localizedDescription
                queued = false
                checking = false
                return
            }
            var found = [UsbProblem: [Readiness.Item]]()
            for (kind, items) in report.problems { UsbProblem(rawValue: kind).map { found[$0] = items } }
            if !absent.isEmpty { found[.missing, default: []] += absent.map { .init(id: $0, note: "Not in the library") } }
            found[.waiting] = job.tracks.filter { waiting.contains($0.id) }.map { .init(id: $0.id, note: "") }
            if player.convert { found[.limited] = nil }
            problems = found.filter { !$0.value.isEmpty }
            needed = report.bytes
            checking = false
            if queued { queued = false; start() }
        }
    }
    func setConvert(_ on: Bool) { player.convert = on }
    func leaveOut(_ kind: UsbProblem) { leftOut.formUnion(problems[kind, default: []].map(\.id)) }

    func appear() {
        lib.stick.look()
        guard !lib.previews else { return }
        volumes = UsbVolume.mounted()
        look()
        if phase == .done(ejected: true), !volumes.isEmpty { clear() }
        if location == nil, volumes.count == 1 { inspect(volumes[0].url) }
    }
    private func look() {
        let known = Set(volumes.map(\.url.path))
        struct Found: Decodable { let drives: [UsbDrive] }
        Task {
            let found = try? await Task.detached(priority: .utility) { try JSONDecoder().decode(Found.self, from: ExportTool.run(["--drives"])) }.value
            drives = (found?.drives ?? []).filter { known.isDisjoint(with: $0.volumes) }
        }
    }
    func gone(_ root: URL) {
        guard !UsbVolume.mounted().contains(where: { $0.url.path == root.path }) else { return }
        volumes.removeAll { $0.url.path == root.path }
        if let format {
            guard format.step != .running, format.drive?.volumes.contains(root.path) == true else { return }
            endFormat()
        }
        guard let location, location.path == root.path || location.path.hasPrefix(root.path + "/") else { return }
        if case .done = phase { phase = .done(ejected: true); return }
        guard phase == .idle else { return }
        clear()
        status = "The USB was disconnected."
    }
    func clear() { leave(); generation = UUID(); destination = nil; location = nil; diff = nil; reading = false; phase = .idle; status = "" }
    func browse() {
        let panel = NSOpenPanel()
        panel.title = "Choose a USB or an empty folder"
        panel.canChooseDirectories = true; panel.canChooseFiles = false; panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        inspect(url)
    }
    private var used: [String] {
        let songs = Set(lib.tracks.values.map { ($0.path as NSString).deletingLastPathComponent })
        return songs.sorted() + [studioURL("Data").path, Bundle.main.bundlePath]
    }
    func beginFormat(_ target: String) {
        guard phase == .idle else { return }
        show(FormatModel(target, keep: used))
        format?.read()
    }
    func show(_ step: FormatModel) { format = step; status = ""; phase = .formatting }
    func endFormat() {
        let last = format
        format = nil; phase = .idle
        guard last?.step == .failed else { return }
        if last?.erased == false, let location { inspect(location) } else { clear(); appear() }
    }
    func erase() {
        guard let format, !lib.exportBusy else { return }
        lib.exportBusy = true
        Task {
            let done = await format.run()
            lib.exportBusy = false
            guard let done else { return }
            self.format = nil
            volumes = UsbVolume.mounted(); drives = []
            inspect(URL(fileURLWithPath: done.path, isDirectory: true), note: "Formatted as \(done.filesystem) and checked.")
        }
    }
    func inspect(_ choice: URL, note: String = "") {
        let url = UsbVolume.real(choice)
        let id = UUID()
        if !lib.previews { volumes = UsbVolume.mounted() }
        queued = false
        leave()
        generation = id; location = url; destination = nil; diff = nil; reading = true; phase = .idle
        openUSB = []; status = ""
        let source = library, grouped = grouped
        Task {
            do {
                let (d, compare, stick, problem, mended) = try await Task.detached(priority: .utility) { try UsbKeep.read(url, source, empty: grouped) }.value
                guard generation == id else { return }
                destination = d
                diff = compare
                sync.problem = problem
                if let stick { meet(stick) }
                if !mended.isEmpty { status = mended }
                if d.writable { status = note; check() }
                openUSB = d.tree.leaves < 12 ? d.tree.folders : d.tree.folders.intersection(lib.opened)
            } catch {
                guard generation == id else { return }
                status = error.localizedDescription
            }
            reading = false
        }
    }
    func edited(_ songs: [Song]) -> [String]? {
        let found = songs.filter { song in song.protected && lib.original[song.id].map { !EditGroup.cues.same($0, song) } == true }
        return found.isEmpty ? nil : found.map(\.id)
    }
    func job(for target: ManagerDestination?) -> ExportJob {
        let songs = plan.songs.compactMap { lib.tracks[$0] }, stick = lib.stick
        return ExportJob(destination: target?.url.path ?? "/", categories: menus.cats, sorts: menus.sorts, subColumn: menus.column,
                  tracks: lib.named(songs), usbIdentity: target?.probe?.identity, lists: plan.tree.rows.map { $0.id == Self.track ? $0.item.named("Selected track") : $0.item },
                  playerFiles: stick.settled.files, profile: stick.profile, background: player.background, colorNames: stick.names, convert: player.convert ? true : nil, edited: edited(songs), library: .init(lib.mytags))
    }
    func start() {
        if checking { queued = true; return }
        guard ready, let target = destination else { return }
        let job = job(for: target)
        guard job.tracks.count == plan.songs.count else { status = "A chosen track is unavailable."; return }
        progress.step = ExportProgress(); progress.stopping = false
        lib.exportBusy = true; phase = .running; status = ""
        let line = ExportLine()
        self.line = line
        let progress = progress
        Task {
            do {
                let (result, mark) = try await Task.detached(priority: .utility) {
                    let covers = FileManager.default.temporaryDirectory.appendingPathComponent("nu-usb-covers-\(UUID().uuidString)")
                    defer { try? FileManager.default.removeItem(at: covers) }
                    let songs = UsbKeep.covers(job.tracks, in: covers)
                    let result = try await ExportTool.watch(job.with(songs), line) { step in DispatchQueue.main.async { progress.step = step } }
                    let mark = UsbEject.mark(target.url)
                    UsbKeep.remember(job.with(songs))
                    return (result, mark)
                }.value
                guard result.verified, result.tracks == job.tracks.count, result.destination == job.destination,
                      result.playlists == job.lists.filter({ $0.kind != 1 }).count else { throw CocoaError(.fileReadCorruptFile) }
                (receipt, self.mark) = (result, mark)
                phase = .done(ejected: false)
            } catch let stop as ExportStop where stop.canceled && !stop.partial {
                phase = .idle
                status = "Export canceled. Nothing was written."
            } catch {
                let reason = error.localizedDescription
                status = reason.hasSuffix(".") ? reason : reason + "."
                phase = .failed
            }
            self.line = nil
            lib.exportBusy = false
        }
    }
    func cancel() {
        progress.stopping = true
        line?.cancel()
    }
    func eject() {
        guard let url = location, !folder else { return }
        let mark = mark, name = destination?.name ?? "USB"
        Task {
            do { try await Task.detached { try UsbEject.run(url, mark, name: name) }.value; phase = .done(ejected: true) }
            catch { status = error.localizedDescription }
        }
    }
    func reveal(_ id: String) {
        guard lib.tracks[id] != nil else { return }
        lib.panel = nil
        if !lib.rows.contains(id) { lib.choose("all") }
        lib.selected = id
    }
}

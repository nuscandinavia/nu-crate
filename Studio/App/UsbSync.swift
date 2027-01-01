import AppKit
import SwiftUI
import StudioKit

struct UsbChoice: Codable, Equatable {
    var schema = 0
    var name = ""
    var lists = [String](), songs = [String](), without = [String]()
    var permit = false
    var like: String?
}

struct UsbStick: Decodable {
    var key, name: String
    var paired, pending, both, empty, known: Bool
    var choice: UsbChoice
    var like: UsbLead?
    var matched: [String: Int]
    var loose: [Int]
}

struct UsbSeen: Decodable {
    struct Kept: Decodable { let id: String; let cues: [Point]?; let grid: Bool; let rating, color: Int? }
    struct Point: Decodable {}
    let token: String
    let new, changed, removed, listsNew, listsChanged, listsRemoved: Int
    let bytes, short: Int64
    let kept: [Kept]
    let limited: [String]
    let problems: [String: [Readiness.Item]]
    let split, settings, empty: Bool
    var done: Bool?
    var note: String?

    var line: String {
        let songs = [(new, "new"), (changed, "changed"), (removed, "removed")].filter { $0.0 > 0 }.map { "\($0.formatted()) \($1)" }
        let lists = [(listsNew, "new"), (listsChanged, "changed"), (listsRemoved, "removed")].filter { $0.0 > 0 }.map { "\(count($0, "playlist")) \($1)" }
        if !songs.isEmpty { return songs.joined(separator: ", ") + (bytes > 0 ? "   ·   " + bytes.formatted(.byteCount(style: .file)) : "") }
        if !lists.isEmpty { return lists.joined(separator: ", ") }
        return settings ? "Player settings changed" : split ? "Both libraries get back in step" : "Up to date"
    }
    var lists: String {
        guard new + changed + removed > 0 else { return "" }
        return [(listsNew, "new"), (listsChanged, "changed"), (listsRemoved, "removed")].filter { $0.0 > 0 }.map { "\(count($0, "playlist")) \($1)" }.joined(separator: ", ")
    }
}

struct UsbStop: Decodable, LocalizedError {
    let error: String
    let canceled: Bool
    let kind: String?
    var errorDescription: String? { error.hasSuffix(".") ? error : error + "." }
}

struct UsbSync {
    static let songs = "studio.usb.songs"
    var stick: UsbStick?
    var seen: UsbSeen?
    var tree: ManagerTree?
    var before: Set<String>?
    var look: StickSettings.Own?
    var songs = [String]()
    var drop = Set<String>()
    var loose = false
    var mine = Set<String>()
    var reading = false
    var asking = false
    var problem = ""
    var turn = UUID()
    var receipt: UsbSeen?
    var on: Bool { stick != nil }
}

struct UsbVisit: Encodable {
    let destination: String
    let usbIdentity: String?
    let record: String
    let file: String
    let lists: [Shelf]
    let empty: Bool
}

struct UsbMending: Encodable {
    let destination, record, importer: String
    let permit: Bool
}

struct UsbNote: Encodable {
    let record, key: String
    let choice: UsbChoice
}

struct UsbOrder: Encodable {
    struct Tag: Encodable { let id: UInt32, seq: Int, name: String, attribute: Int, parent: UInt32 }
    struct Source: Encodable {
        let db = 0, file: String, tags: [Tag]?, links: [String: [[UInt32]]]
        @MainActor init(_ all: MyTags) {
            file = UsbKeep.smart
            tags = all.ready ? all.own.enumerated().flatMap { n, group in
                [Tag(id: group.id, seq: n + 1, name: group.name, attribute: 1, parent: 0)]
                    + group.tags.enumerated().map { Tag(id: $1.id, seq: $0 + 1, name: $1.name, attribute: 0, parent: group.id) }
            } : nil
            links = all.ready ? Dictionary(all.links.map { ($0.track, [$0.on, $0.off]) }) { $1 } : [:]
        }
    }
    let destination: String
    let usbIdentity: String?
    let record, importer: String
    let permit: Bool
    let lists: [Shelf]
    let drop, dropSongs: [Int]
    let mine: [String]
    var library: Source?
    var tracks: [Song]
    let categories, sorts: [String]
    let subColumn: String
    let playerFiles: [String: String]?
    let profile: String?
    let background: Int?
    let colorNames: [String]?
    let restyle: Bool
    let convert: Bool
    var edited: [String]
    let expect: String?
    var like: String?
    var songs = [String]()
}

enum UsbKeep {
    nonisolated(unsafe) static var apart: URL?
    static var root: URL { (apart ?? studioURL("Data")).appendingPathComponent("usb") }
    static var smart: String { (apart ?? studioURL("Data")).appendingPathComponent("smart.json").path }
    static let fresh = "No library yet"
    static var importer: String {
        return ""
    }

    static func key(_ volume: URL) -> String? {
        try? volume.resourceValues(forKeys: [.volumeUUIDStringKey]).volumeUUIDString?.uppercased()
    }
    static func choice(_ key: String) -> UsbChoice? {
        (try? Data(contentsOf: root.appendingPathComponent(key + "/choice.json"))).flatMap { try? JSONDecoder().decode(UsbChoice.self, from: $0) }
    }
    static func known() -> [UsbVolume] { apart != nil ? [] : UsbVolume.mounted().filter { key($0.url).flatMap(choice) != nil } }
    struct Mended: Decodable {
        let recovered, note: String?
        var line: String {
            switch recovered {
            case "finished": ["The interrupted update is finished now.", note].compactMap { $0 }.joined(separator: " ")
            case "undone": ["The interrupted update was undone. Update again.", note].compactMap { $0 }.joined(separator: " ")
            case "left": note ?? "The library changed after the interrupted update. Compare it before you update."
            default: note ?? ""
            }
        }
    }
    static func recover(_ destination: String, _ choice: UsbChoice?) throws -> Mended {
        let job = UsbMending(destination: destination, record: root.path, importer: importer, permit: choice?.permit ?? false)
        return try JSONDecoder().decode(Mended.self, from: ExportTool.run(["--recover"], job: job))
    }
    private static let turn = NSLock()
    static func save(_ key: String, _ choice: UsbChoice) {
        turn.lock()
        defer { turn.unlock() }
        _ = try? ExportTool.run(["--choose"], job: UsbNote(record: root.path, key: key, choice: choice))
    }
    static func visit(_ url: URL, _ identity: String?, _ lists: [Shelf], empty: Bool) throws -> UsbStick {
        let job = UsbVisit(destination: url.path, usbIdentity: identity, record: root.path, file: smart, lists: lists, empty: empty)
        return try JSONDecoder().decode(UsbStick.self, from: ExportTool.run(["--stick"], job: job))
    }
    static func read(_ url: URL, _ source: ManagerTree, empty: Bool = false) throws -> (ManagerDestination, ManagerDiff?, UsbStick?, String, String) {
        var d: ManagerDestination?
        var failed: Error?
        do { d = try ManagerDestination.inspect(url) } catch { failed = error }
        if let d, d.blank, !empty || d.blocked != nil { return (d, nil, nil, "", "") }
        var stick: UsbStick?
        var problem = "", mended = ""
        do {
            stick = try visit(url, nil, source.rows.map(\.item), empty: empty)
            if let found = stick, found.pending {
                mended = try recover(url.path, found.choice).line
                d = try? ManagerDestination.inspect(url)
                stick = try visit(url, nil, source.rows.map(\.item), empty: empty)
            }
        } catch { problem = error.localizedDescription; stick = nil }
        if d?.blank ?? true, let stick, stick.empty {
            d = ManagerDestination(url: url, library: .init(name: stick.name, format: fresh, tracks: 0, lists: [], warnings: []), tree: ManagerTree(), probe: nil, blocked: nil, free: UsbVolume.room(url))
        }
        guard let d else { throw failed ?? CocoaError(.fileReadCorruptFile) }
        return (d, ManagerDiff(source, d.tree), stick, problem, mended)
    }
    static func remember(_ job: ExportJob) {
        let order = UsbOrder(destination: job.destination, usbIdentity: nil, record: root.path, importer: importer, permit: false, lists: job.lists.filter { $0.id != UsbModel.view && $0.id != UsbModel.track }, drop: [], dropSongs: [], mine: [],
                             library: job.library, tracks: job.tracks, categories: job.categories, sorts: job.sorts, subColumn: job.subColumn, playerFiles: job.playerFiles, profile: job.profile, background: job.background, colorNames: job.colorNames, restyle: false,
                             convert: job.convert ?? false, edited: job.edited ?? [], expect: nil)
        _ = try? ExportTool.run(["--remember"], job: order)
    }
    static func covers(_ songs: [Song], in folder: URL) -> [Song] {
        songs.map { song in
            var song = song
            let cover = song.artOverride.flatMap { Covers.staged($0, in: folder) } ?? song.cover.path
            if FileManager.default.fileExists(atPath: cover) { song.artwork = cover }
            return song
        }
    }
    static func follow(_ mode: String, _ order: UsbOrder, _ line: ExportLine, _ report: @escaping @Sendable (ExportProgress) -> Void) async throws -> UsbSeen {
        let covers = FileManager.default.temporaryDirectory.appendingPathComponent("nu-usb-covers-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: covers) }
        var order = order
        order.tracks = Self.covers(order.tracks, in: covers)
        let decoder = JSONDecoder()
        let last = try await ExportTool.follow([mode], order, line) {
            if let step = try? decoder.decode(ExportProgress.self, from: $0) { report(step) }
        }
        if let stop = try? decoder.decode(UsbStop.self, from: last) { throw stop }
        guard let seen = try? decoder.decode(UsbSeen.self, from: last) else {
            throw UsbStop(error: "The update stopped unexpectedly. Read the USB again", canceled: false, kind: nil)
        }
        return seen
    }
}

@MainActor enum UsbMend {
    static func look(_ lib: Library) {
        guard !lib.previews, !lib.exportBusy else { return }
        let left = UsbVolume.mounted().compactMap { volume in UsbKeep.key(volume.url).map { (volume, $0) } }
            .filter { FileManager.default.fileExists(atPath: UsbKeep.root.appendingPathComponent($0.1 + "/open").path) }
        guard !left.isEmpty else { return }
        lib.exportBusy = true
        Task {
            var done = [String](), told = [String]()
            for (volume, key) in left {
                let found = try? await Task.detached(priority: .utility) { try UsbKeep.recover(volume.url.path, UsbKeep.choice(key)) }.value
                if found?.recovered != nil, found?.recovered != "left" { done.append(volume.name) }
                if let note = found?.note ?? (found?.recovered == "left" ? found?.line : nil) { told.append(volume.name + ": " + note) }
            }
            lib.exportBusy = false
            if !done.isEmpty { lib.hint("The library on \(done.formatted(.list(type: .and).locale(Locale(identifier: "en_US")))) is in order again.") }
            if !told.isEmpty { lib.message = told.joined(separator: " ") }
        }
    }
}

extension UsbModel {
    var closed: Bool { phase == .failed || phase == .done(ejected: false) || phase == .done(ejected: true) }
    var usable: Bool { sync.on && phase == .idle && !reading }
    var updates: Bool { usable && sync.seen.map { !$0.empty && $0.short == 0 } == true && !sync.reading && plan.tree.omitted == 0 }

    func meet(_ stick: UsbStick) {
        var next = UsbSync()
        next.stick = stick
        next.before = selected
        next.look = lib.stick.choices
        next.songs = stick.choice.songs
        var ticks = Set(stick.choice.lists)
        next.songs.removeAll(where: withheld.contains)
        next.songs += sent.filter { !next.songs.contains($0) }
        if !next.songs.isEmpty { ticks.insert(UsbSync.songs) }
        next.tree = shelves(next.songs)
        meeting = true
        sync = next
        let leaves = Set(local.rows.filter { !$0.folder && !$0.item.unavailable }.map(\.id))
        leftOut = Set(stick.choice.without).union(withheld).subtracting(sent)
        selected = ticks.union(asked).intersection(leaves)
        choose()
        meeting = false
        heed?(true)
    }
    func leave() {
        guard let before = sync.before else { sync = UsbSync(); return }
        sync = UsbSync()
        leftOut = []
        selected = before
    }
    func shelves(_ songs: [String]) -> ManagerTree {
        let lists = [single].compactMap { $0 } + library.rows.map(\.item)
        guard !songs.isEmpty else { return ManagerTree(lists) }
        return ManagerTree([Shelf(id: UsbSync.songs, name: "Single tracks", parent: "root", order: -1, kind: 0, ids: songs, unavailable: false)] + lists)
    }
    var choice: UsbChoice {
        var choice = sync.stick?.choice ?? UsbChoice()
        choice.lists = selected.subtracting([UsbSync.songs, Self.track]).sorted()
        choice.songs = selected.contains(UsbSync.songs) ? sync.songs : []
        if selected.contains(Self.track), let id = single?.ids.first, !choice.songs.contains(id) { choice.songs.append(id) }
        choice.without = leftOut.sorted()
        choice.name = sync.stick?.name ?? choice.name
        return choice
    }
    private func keep() {
        guard !lib.previews || UsbKeep.apart != nil, let stick = sync.stick, choice != stick.choice else { return }
        let choice = choice
        sync.stick?.choice = choice
        Task.detached(priority: .utility) { UsbKeep.save(stick.key, choice) }
    }
    func order(_ expect: String?) -> UsbOrder? {
        guard let stick = sync.stick, let url = location else { return nil }
        let songs = plan.songs.compactMap { lib.tracks[$0] }
        let gone = stick.matched.filter { !selected.contains($0.key) && !local.folders.contains($0.key) }.map(\.value)
        return UsbOrder(destination: url.path, usbIdentity: destination?.probe?.identity, record: UsbKeep.root.path, importer: UsbKeep.importer, permit: stick.choice.permit,
                        lists: plan.tree.rows.map(\.item).filter { $0.id != UsbSync.songs && $0.id != Self.track }, drop: (gone + sync.drop.compactMap(Int.init)).sorted(),
                        dropSongs: sync.loose ? stick.loose : [], mine: sync.mine.sorted(), library: .init(lib.mytags), tracks: lib.named(songs),
                        categories: menus.cats, sorts: menus.sorts, subColumn: menus.column, playerFiles: lib.stick.settled.files,
                        profile: lib.stick.profile, background: player.background, colorNames: lib.stick.names, restyle: sync.look != lib.stick.choices, convert: player.convert, edited: edited(songs) ?? [], expect: expect, like: stick.like?.root)
    }
    func foresee() {
        guard sync.on, phase == .idle else { return }
        let turn = UUID()
        sync.turn = turn
        sync.reading = true
        sync.problem = ""
        seeing?.cancel()
        let line = ExportLine()
        seeing = line
        Task {
            try? await Task.sleep(for: .milliseconds(lib.previews ? 0 : 350))
            guard sync.turn == turn else { return }
            keep()
            guard let order = order(nil) else { return }
            do {
                let seen = try await Task.detached(priority: .userInitiated) { try await UsbKeep.follow("--preview", order, line) { _ in } }.value
                guard sync.turn == turn else { return }
                sync.seen = seen
            } catch {
                guard sync.turn == turn else { return }
                sync.seen = nil
                sync.problem = error.localizedDescription
            }
            sync.reading = false
        }
    }
    func askUpdate() {
        guard updates else { return }
        if sync.stick?.choice.permit == true { startUpdate() } else { sync.asking = true }
    }
    func allow() {
        sync.asking = false
        guard let stick = sync.stick else { return }
        var choice = choice
        choice.permit = true
        sync.stick?.choice = choice
        let saved = choice
        Task {
            await Task.detached { UsbKeep.save(stick.key, saved) }.value
            startUpdate()
        }
    }
    func startUpdate() {
        guard updates, !lib.exportBusy, let url = location, let order = order(sync.seen?.token) else { return }
        progress.step = ExportProgress(stage: "reading"); progress.stopping = false
        lib.exportBusy = true; phase = .running; status = ""
        let line = ExportLine(), progress = progress
        self.line = line
        Task {
            do {
                let (seen, mark) = try await Task.detached(priority: .utility) {
                    (try await UsbKeep.follow("--update", order, line) { step in DispatchQueue.main.async { progress.step = step } }, UsbEject.mark(url))
                }.value
                (sync.receipt, self.mark) = (seen, mark)
                sync.look = lib.stick.choices
                phase = .done(ejected: false)
            } catch let stop as UsbStop where stop.canceled || stop.kind == "changed" || stop.kind == "room" {
                phase = .idle
                status = stop.canceled ? "Update canceled. The USB is as it was." : stop.localizedDescription
                sync.seen = nil
                foresee()
            } catch {
                status = error.localizedDescription
                phase = .failed
            }
            self.line = nil
            lib.exportBusy = false
        }
    }
    func remove(_ row: ManagerTree.Row) {
        let inside = destination?.tree.rows.filter { $0.id == row.id || $0.ancestors.contains(row.id) } ?? []
        let ids = Set(inside.map(\.id)), own = Set((sync.stick?.matched ?? [:]).filter { ids.contains(String($0.value)) }.map(\.key))
        if leaving(row) {
            sync.drop.subtract(ids)
            selected.formUnion(own.subtracting(local.folders))
        } else {
            sync.drop.formUnion(ids.subtracting((sync.stick?.matched ?? [:]).values.map(String.init)))
            selected.subtract(own)
        }
        foresee()
    }
    func leaving(_ row: ManagerTree.Row) -> Bool {
        guard let stick = sync.stick else { return false }
        if sync.drop.contains(row.id) { return true }
        guard !row.folder, let own = stick.matched.first(where: { String($0.value) == row.id })?.key else { return false }
        return !selected.contains(own)
    }
    func useMine(_ ids: [String]) { sync.mine.formUnion(ids); foresee() }
}

struct UsbUpdateNotes: View {
    @ObservedObject var usb: UsbModel
    @State private var kept = false

    private var stays: String {
        guard let seen = usb.sync.seen, !seen.kept.isEmpty else { return "" }
        let cues = seen.kept.filter { $0.cues != nil || $0.grid }.count
        return cues > 0 ? "\(count(seen.kept.count, "track")) changed on the player" : "\(count(seen.kept.count, "track")) rated on the player"
    }
    private func note(_ point: UsbSeen.Kept) -> String {
        [point.cues.map { $0.isEmpty ? "Cues deleted" : count($0.count, "cue") }, point.grid ? "Grid" : nil,
         point.rating.map { $0 == 0 ? "No rating" : String(repeating: "★", count: $0) }, point.color == nil ? nil : "Color"].compactMap { $0 }.joined(separator: "   ·   ")
    }
    private func text(_ kind: String, _ n: Int) -> String {
        let tracks = count(n, "track")
        switch kind {
        case "missing": return "\(tracks) missing on this Mac"
        case "large": return "\(tracks) over 4 GB"
        default: return UsbProblem(rawValue: kind)?.text(n) ?? tracks
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let seen = usb.sync.seen {
                if seen.short > 0 { UsbNotice(text: "\(seen.short.formatted(.byteCount(style: .file))) more room needed on \(usb.sync.stick?.name ?? "the USB")", blocks: true) {} }
                if !seen.kept.isEmpty {
                    UsbNotice(text: stays + ". The player's version stays", blocks: false) {
                        HStack(spacing: 14) {
                            Button { usb.useMine(seen.kept.map(\.id)) } label: { Text("Use mine") }
                            Button { kept = true } label: { Text("Show").foregroundStyle(Theme.secondary) }
                                .popover(isPresented: $kept, arrowEdge: .trailing) {
                                    UsbProblemList(usb: usb, title: stays, items: seen.kept.map { .init(id: $0.id, note: note($0)) })
                                }
                        }
                    }
                }
                ForEach(seen.problems.keys.sorted(), id: \.self) { kind in
                    let items = seen.problems[kind] ?? []
                    UsbUpdateProblem(usb: usb, title: text(kind, items.count), items: items)
                }
            }
            if let limited = usb.sync.seen?.limited, !limited.isEmpty, !usb.player.convert {
                UsbNotice(text: UsbProblem.limited.text(limited.count), blocks: false) { Button { usb.setConvert(true) } label: { Text("Convert to AIFF") } }
            } else if usb.player.convert {
                UsbNotice(text: "FLAC, ALAC and AAC become AIFF on the USB", blocks: false) { Button { usb.setConvert(false) } label: { Text("Keep originals") } }
            }
            if !usb.leftOut.isEmpty {
                UsbNotice(text: "\(count(usb.leftOut.count, "track")) kept off this USB", blocks: false) { Button { usb.leftOut = [] } label: { Text("Put back") } }
            }
            if usb.sync.stick?.both == false, usb.sync.stick?.empty == false {
                UsbNotice(text: "The update adds the library that newer or older players miss", blocks: false) {}
            }
        }.padding(.horizontal, 22)
    }
}

private struct UsbUpdateProblem: View {
    let usb: UsbModel
    let title: String
    let items: [Readiness.Item]
    @State private var open = false
    var body: some View {
        UsbNotice(text: title + ". Skipped", blocks: false) {
            Button { open = true } label: { Text("Show").foregroundStyle(Theme.secondary) }
                .popover(isPresented: $open, arrowEdge: .trailing) { UsbProblemList(usb: usb, title: title, items: items) }
        }
    }
}

struct UsbShelfMenu: ViewModifier {
    let lib: Library
    let shelf: String

    func body(content: Content) -> some View {
        content.contextMenu {
            Button(PlayingOrder.name) { lib.orderList(shelf) }
            UsbShelfButton(lib: lib, shelf: shelf)
        }
    }
}

struct UsbShelfButton: View {
    let lib: Library
    let shelf: String

    var body: some View {
        Button("Export to USB…") {
            UsbModel.wanted = shelf
            lib.panel = .manager
        }
    }
}

struct UsbRowMenu: ViewModifier {
    let gone: Bool
    let remove: (() -> Void)?
    func body(content: Content) -> some View {
        if let remove {
            content.contextMenu { Button(gone ? "Keep on USB" : "Remove from USB", action: remove) }
        } else { content }
    }
}

struct UsbQuestion: ViewModifier {
    @ObservedObject var usb: UsbModel
    func body(content: Content) -> some View {
        content.alert("Update “\(usb.sync.stick?.name ?? "USB")”?", isPresented: $usb.sync.asking) {
            Button("Cancel", role: .cancel) {}
            Button("Update") { usb.allow() }
        } message: {
            Text("Only what differs is written. The USB's own history, playlists and files stay, and a copy of its library is kept on this Mac."
                + (usb.sync.stick?.paired == true ? " The history import from this USB waits until the update is done." : ""))
        }
    }
}

extension UsbModel {
    static func menu(_ ids: [String], _ lib: Library) -> [(String, @MainActor () -> Void)] {
        let several = ids.count == 1 ? "" : " " + trackCount(ids.count)
        var out: [(String, @MainActor () -> Void)] = [("Export\(several) to USB…", { sent = ids; lib.panel = .export })]
        if !UsbKeep.known().isEmpty { out.append(("Remove\(several) from USB…", { withheld = ids; lib.panel = .manager })) }
        return out
    }
}

struct UsbWatch: ViewModifier {
    let lib: Library
    func body(content: Content) -> some View {
        content
            .onAppear { UsbMend.look(lib) }
            .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didMountNotification)) { _ in UsbMend.look(lib) }
    }
}

extension Text {
    @ViewBuilder func fitting(_ short: String?) -> some View {
        if let short { ViewThatFits(in: .horizontal) { self; Text(short) } } else { self }
    }
}

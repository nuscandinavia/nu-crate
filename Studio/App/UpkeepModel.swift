import AppKit
import StudioKit

@_silgen_name("nu_upkeep_start")
private func upkeepStart(_ input: UnsafePointer<UInt8>?, _ length: Int) -> OpaquePointer?
@_silgen_name("nu_upkeep_state")
private func upkeepState(_ check: OpaquePointer, _ stage: UnsafeMutablePointer<UInt32>, _ done: UnsafeMutablePointer<Int>, _ total: UnsafeMutablePointer<Int>) -> Int32
@_silgen_name("nu_upkeep_result")
private func upkeepResult(_ check: OpaquePointer, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_upkeep_close")
private func upkeepClose(_ check: OpaquePointer)
@_silgen_name("nu_upkeep_book")
private func upkeepBook(_ path: UnsafePointer<UInt8>?, _ length: Int, _ edit: UnsafePointer<UInt8>?, _ count: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_upkeep_facts")
private func upkeepFacts(_ path: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct UpkeepReport: Decodable, Equatable {
    struct Facts: Codable, Equatable {
        let seconds: Double
        let rate, bits, kbps, kind, size: Int
        var plain: [String: Any] { ["seconds": seconds, "rate": rate, "bits": bits, "kbps": kbps, "kind": kind, "size": size] }
        var form: String { [1: "MP3", 4: "M4A", 5: "FLAC", 11: "WAV", 12: "AIFF"][kind] ?? "" }
        var text: String {
            let rate = (Double(rate) / 1000).formatted(.number.precision(.fractionLength(0...1))) + " kHz"
            return form + ([1, 4].contains(kind) ? "  \(kbps) kbps" : "  \(bits) bit") + "  " + rate
        }
    }
    struct Volume: Decodable, Equatable { let name: String; let count: Int }
    struct Choice: Decodable, Equatable { let path, why: String; let fits, sure: Bool; let facts: Facts }
    struct Lost: Decodable, Equatable, Identifiable { let id: String; var options: [Choice] }
    struct Add: Decodable, Equatable {
        let name, from: String
        let text: String?
        var plain: [String: Any] { ["name": name, "from": from, "text": text ?? ""] }
        var groups: [String] { ["year": ["released", "year"], "original": ["originalArtist"], "album": ["album", "albumArtist"]][name] ?? [name] }
    }
    struct Member: Decodable, Equatable, Identifiable { let id: String; let here: Bool; let start: Double?; let facts: Facts?; let comment: String; let adds: [Add] }
    struct Group: Decodable, Equatable, Identifiable {
        let kind: String
        var sure: Bool
        var why: [String]
        var keep, file: String
        let tracks: [Member]
        var id: String { tracks.map(\.id).sorted().joined(separator: " ") }
        var ids: [String] { tracks.map(\.id) }
        func member(_ id: String) -> Member? { tracks.first { $0.id == id } }
        var gap: Double? {
            keep == file ? 0 : member(keep)?.start.flatMap { a in member(file)?.start.map { abs($0 - a) } }
        }
        var ready: Bool { member(file)?.here == true && gap.map { $0 <= 0.0015 } ?? false }
    }
    let checked: Int
    var volumes: [Volume]
    var unreadable: [String]
    var missing: [Lost]
    var groups: [Group]
    var apart: Int
    var clear: Bool { volumes.isEmpty && unreadable.isEmpty && missing.isEmpty && groups.isEmpty }
}

@MainActor final class Upkeep: ObservableObject {
    nonisolated static let folder = "check", name = "Library check", book = "library-check.json"
    enum Phase: Equatable { case idle, checking(String, Double?), done, failed(String) }
    private struct Done {
        let receipt: String, report: UpkeepReport?, shelves: [(id: String, was: [String], now: [String])], merged: [[String]], left: [String]
        let gone: [String], moved: [String: String], title: String
        var own = [String: String]()
    }

    @Published private(set) var phase = Phase.idle
    @Published private(set) var report: UpkeepReport?
    @Published private(set) var writing: String?
    @Published private(set) var left = [String]()
    @Published private(set) var lists = [String: Int]()
    @Published var open: String?
    @Published var asking = false
    @Published private(set) var undoable = false
    private(set) var undoOrder = 0
    private var last: Done? { didSet { undoable = last != nil; undoOrder = undoable ? lib?.editOrder.record() ?? 0 : 0 } }
    private var check: OpaquePointer?
    private var timer: Timer?
    private var gone = Set<String>(), moved = [String: String]()
    private weak var lib: Library?
    var library = LibraryRefresh.home, backups: URL?
    var program = LibraryBridge.files.tool, words = LibraryBridge.files.words

    init(_ lib: Library) { self.lib = lib }

    private var notes: URL? { lib?.data.appendingPathComponent(Self.book) }
    var busy: Bool { if case .checking = phase { return true } else { return writing != nil } }
    var sureFiles: [(UpkeepReport.Lost, UpkeepReport.Choice)] { (report?.missing ?? []).compactMap { lost in lost.options.first { $0.sure }.map { (lost, $0) } } }
    var sureGroups: [UpkeepReport.Group] { (report?.groups ?? []).filter { $0.sure && $0.ready } }

    func start() {
        guard !busy, let lib else { return }
        let edited = Set(lib.history.lazy.filter { $0.placed != nil }.map(\.original.id))
        note([:])
        var request: [String: Any] = ["catalog": lib.data.appendingPathComponent("catalog.json").path, "cache": lib.data.appendingPathComponent("library-check-cache.json").path,
                                      "edited": Array(edited), "apart": apart]
        let local = lib.whole.tracks.filter { lib.local($0.id) }
        if !local.isEmpty, let rows = (try? JSONEncoder().encode(local)).flatMap({ try? JSONSerialization.jsonObject(with: $0) as? [[String: Any]] }) {
            request["more"] = zip(rows, local).map { row, song in row.merging(lib.whole.facts[song.id]?.size.map { ["size": $0] } ?? [:]) { $1 } }
        }
        guard let input = try? JSONSerialization.data(withJSONObject: request),
              let made = input.withUnsafeBytes({ upkeepStart($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }) else {
            phase = .failed("The check could not start.")
            return
        }
        check = made
        phase = .checking("Looking for files", nil)
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.follow() } }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func follow() {
        guard let check else { return }
        var stage: UInt32 = 0, done = 0, total = 0
        let state = upkeepState(check, &stage, &done, &total)
        if state == 0 {
            let names = ["Looking for files", "Looking for files", "Searching the music folders", "Reading waveforms", "Comparing sound"]
            let next = Phase.checking(names[min(Int(stage), 4)], total > 0 ? Double(done) / Double(total) : nil)
            if phase != next { phase = next }
            return
        }
        let found = state == 1 ? kernelAnswer { upkeepResult(check, $0) } : nil
        finish()
        guard let found, let report = try? JSONDecoder().decode(UpkeepReport.self, from: found) else {
            phase = .failed("The library could not be checked.")
            return
        }
        show(report)
    }

    private func finish() {
        timer?.invalidate()
        timer = nil
        if let check { upkeepClose(check) }
        check = nil
    }

    func cancel() {
        guard case .checking = phase else { return }
        finish()
        phase = report == nil ? .idle : .done
    }

    private func show(_ found: UpkeepReport) {
        guard let lib else { return }
        var next = found
        gone = gone.filter { lib.tracks[$0] != nil }
        moved = moved.filter { lib.tracks[$0.key].map { $0.path } != $0.value }
        next.groups = next.groups.filter { group in group.ids.allSatisfy { lib.tracks[$0] != nil && !gone.contains($0) } }.map { group in
            var group = group
            if let doubt = unsaved(group), !group.why.contains(doubt) {
                group.sure = false
                group.why = group.why.filter { !$0.hasPrefix("The audio is") } + [doubt]
            }
            return group
        }
        next.missing = next.missing.filter { lib.tracks[$0.id] != nil && moved[$0.id] == nil && !gone.contains($0.id) }
        next.unreadable = next.unreadable.filter { lib.tracks[$0] != nil && moved[$0] == nil }
        let ids = Set(next.groups.flatMap(\.ids))
        var count = [String: Int]()
        for list in lib.lists where list.kind != 1 && list.kind != 4 { for id in Set(list.ids) where ids.contains(id) { count[id, default: 0] += 1 } }
        lists = count
        let used = Set(lib.catalog.tracks.lazy.map(\.path))
        left = left.filter { !used.contains($0) }
        report = next
        phase = .done
        if let open, !next.groups.contains(where: { $0.id == open }) { self.open = nil }
    }

    private(set) var apart = [String]()

    private func note(_ edit: [String: Any]) {
        guard var path = notes?.path, let edit = try? JSONSerialization.data(withJSONObject: edit) else { return }
        let found = edit.withUnsafeBytes { edit in
            path.withUTF8 { path in kernelAnswer { upkeepBook(path.baseAddress, path.count, edit.bindMemory(to: UInt8.self).baseAddress, edit.count, $0) } }
        }
        guard let found, let book = (try? JSONSerialization.jsonObject(with: found)) as? [String: Any] else { return }
        if book["error"] != nil {
            lib?.message = "The choice could not be saved."
            return
        }
        left = book["left"] as? [String] ?? []
        apart = (book["apart"] as? [[String]] ?? []).map { $0.sorted().joined(separator: " ") }
    }

    func retreat() -> Bool {
        if asking { asking = false; return true }
        if open != nil { open = nil; return true }
        return false
    }

    func pick(_ group: UpkeepReport.Group, keep: String? = nil, file: String? = nil) {
        guard let at = report?.groups.firstIndex(where: { $0.id == group.id }) else { return }
        if let keep { report?.groups[at].keep = keep }
        if let file { report?.groups[at].file = file }
    }

    func keepApart(_ group: UpkeepReport.Group) {
        note(["apart": [group.ids.sorted()]])
        report?.groups.removeAll { $0.id == group.id }
        report?.apart += 1
        open = nil
    }

    func bringBack() {
        note(["together": true])
        start()
    }

    func forget() { note(["taken": left]) }

    func reveal(_ paths: [String]) {
        NSWorkspace.shared.activateFileViewerSelecting(paths.prefix(200).map { URL(fileURLWithPath: $0) })
    }

    func choose(_ lost: UpkeepReport.Lost) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio]
        panel.message = lib?.tracks[lost.id].map { "Choose the file for “\($0.title)”." } ?? ""
        guard panel.runModal() == .OK, let url = panel.url else { return }
        take(url.path, for: lost)
    }

    func take(_ path: String, for lost: UpkeepReport.Lost) {
        guard let lib, let song = lib.tracks[lost.id], let at = report?.missing.firstIndex(where: { $0.id == lost.id }) else { return }
        if let other = lib.catalog.tracks.first(where: { $0.path == path }) {
            lib.message = "“\(other.title)” already uses this file."
            return
        }
        var name = path
        let found = name.withUTF8 { path in kernelAnswer { upkeepFacts(path.baseAddress, path.count, $0) } }
        guard let found, let facts = try? JSONDecoder().decode(UpkeepReport.Facts.self, from: found) else {
            lib.message = "This file cannot be read as music."
            return
        }
        let away = song.duration > 0 ? Int(abs(facts.seconds - song.duration).rounded()) : 0
        let why = "Chosen by you" + (away > 1 ? ", \(away) seconds \(facts.seconds > song.duration ? "longer" : "shorter")" : "")
        report?.missing[at].options.removeAll { $0.path == path }
        report?.missing[at].options.insert(.init(path: path, why: why, fits: true, sure: false, facts: facts), at: 0)
    }

    func own(_ id: String) -> Set<String> {
        guard let lib, let old = lib.original[id], let new = lib.tracks[id], old != new else { return [] }
        return Set(EditGroup.allCases.filter { !$0.same(old, new) }.map(\.rawValue))
    }

    func adds(_ group: UpkeepReport.Group) -> [UpkeepReport.Add] {
        let own = own(group.keep)
        return (group.member(group.keep)?.adds ?? []).filter { own.isDisjoint(with: $0.groups) }
    }

    private func unsaved(_ group: UpkeepReport.Group) -> String? {
        guard let lib else { return nil }
        if group.ids.contains(where: { $0 != group.keep && lib.tracks[$0] != lib.original[$0] }) { return "The other track has edits from NU CRATE" }
        let lost = own(group.keep).contains("comment") && group.member(group.keep)?.adds.contains { $0.name == "comment" } == true
        return lost ? "Publish the new comment first to keep both" : nil
    }

    private func named(_ id: String) -> [String: Any]? {
        lib.flatMap { lib in (lib.original[id] ?? lib.tracks[id]).map { ["id": id, "uuid": $0.uuid, "path": $0.path, "anlz": $0.anlz] } }
    }

    private func place(_ own: [String: String], force: Bool = false) {
        for (id, path) in own { lib?.movedSong(id, to: path, force: force) }
    }

    func relink(_ all: [(UpkeepReport.Lost, UpkeepReport.Choice)]) {
        guard let lib, !busy else { return }
        let own = Dictionary(all.filter { lib.local($0.0.id) }.map { ($0.0.id, $0.1.path) }, uniquingKeysWith: { a, _ in a })
        let old = own.keys.reduce(into: [String: String]()) { $0[$1] = lib.whole.places[$1].map { lib.whole.tracks[$0].path } }
        let jobs = all.filter { own[$0.0.id] == nil }
        func done(_ receipt: String, _ moves: [String: String]) {
            let before = report, moves = moves.merging(own) { a, _ in a }
            place(own)
            report?.missing.removeAll { moves[$0.id] != nil }
            moved.merge(moves) { $1 }
            last = Done(receipt: receipt, report: before, shelves: [], merged: [], left: [], gone: [], moved: moves, title: trackCount(moves.count) + " relinked", own: old)
        }
        guard !jobs.isEmpty else {
            guard !own.isEmpty else { return }
            done("", [:])
            return lib.hint((last?.title ?? "") + ". ⌘Z undoes it.")
        }
        let plan = jobs.compactMap { lost, choice in named(lost.id)?.merging(["to": choice.path, "facts": choice.facts.plain]) { $1 } }
        let moves = Dictionary(jobs.map { ($0.0.id, $0.1.path) }, uniquingKeysWith: { a, _ in a })
        guard !plan.isEmpty, plan.count == jobs.count else { return }
        write(["relink": plan]) { _, receipt in done(receipt, moves) }
    }

    func merge(_ groups: [UpkeepReport.Group]) {
        asking = false
        guard let lib, !groups.isEmpty, groups.allSatisfy(\.ready) else { return }
        if let report, let doubt = groups.lazy.filter(\.sure).compactMap({ self.unsaved($0) }).first {
            show(report)
            lib.message = doubt + "."
            return
        }
        var plan = [[String: Any]](), pairs = [String: String](), spare = [String]()
        for group in groups {
            func side(_ id: String) -> [String: Any]? { named(id)?.merging(["comment": group.member(id)?.comment ?? ""]) { $1 } }
            guard let keep = side(group.keep), let facts = group.member(group.file)?.facts else { return }
            let drop = group.ids.filter { $0 != group.keep }.compactMap(side)
            guard drop.count == group.tracks.count - 1 else { return }
            plan.append(["keep": keep, "drop": drop, "file": group.file, "facts": facts.plain, "adds": adds(group).map(\.plain), "rating": !own(group.keep).contains("rating")])
            for id in group.ids where id != group.keep { pairs[id] = group.keep }
            let used = lib.original[group.file]?.path
            spare += group.tracks.filter(\.here).compactMap { lib.original[$0.id]?.path }.filter { $0 != used }
        }
        write(["merge": plan]) { upkeep, receipt in
            let before = upkeep.report, done = Set(groups.map(\.id)), merged = pairs.map { [$0.key, $0.value] }
            let shelves = lib.custom.compactMap { shelf -> (id: String, was: [String], now: [String])? in
                guard shelf.ids.contains(where: { pairs[$0] != nil }) else { return nil }
                var seen = Set(shelf.ids.filter { pairs[$0] == nil })
                let now = shelf.ids.compactMap { id in pairs[id].map { seen.insert($0).inserted ? $0 : nil } ?? id }
                return (shelf.id, shelf.ids, now)
            }
            upkeep.shelve(shelves.map { ($0.id, $0.was, $0.now) })
            let tagged = lib.tagList.filter { pairs[$0] != nil }
            if !tagged.isEmpty {
                lib.editTags(.add, tagged.compactMap { pairs[$0] })
                lib.editTags(.remove, tagged)
            }
            upkeep.gone.formUnion(pairs.keys)
            upkeep.note(["merged": merged, "left": spare])
            upkeep.report?.groups.removeAll { done.contains($0.id) }
            upkeep.open = nil
            upkeep.last = Done(receipt: receipt, report: before, shelves: shelves, merged: merged, left: spare, gone: Array(pairs.keys), moved: [:],
                               title: groups.count == 1 ? "1 duplicate merged" : "\(groups.count.formatted()) duplicates merged")
            lib.past.refresh()
        }
    }

    private func shelve(_ changes: [(id: String, was: [String], now: [String])]) {
        guard let lib, !changes.isEmpty else { return }
        lib.persist(lib.custom.map { shelf in
            guard let change = changes.first(where: { $0.id == shelf.id && $0.was == shelf.ids }) else { return shelf }
            var next = shelf
            next.ids = change.now
            return next
        })
    }

    func undo() -> Bool {
        guard writing == nil, let done = last else { return false }
        guard !done.receipt.isEmpty else {
            place(done.own, force: true)
            for id in done.moved.keys { moved[id] = nil }
            (report, last) = (done.report, nil)
            lib?.hint("Undone.")
            return true
        }
        write(["undo": done.receipt]) { upkeep, _ in
            upkeep.place(done.own, force: true)
            upkeep.shelve(done.shelves.map { ($0.id, $0.now, $0.was) })
            upkeep.gone.subtract(done.gone)
            for id in done.moved.keys { upkeep.moved[id] = nil }
            if !done.merged.isEmpty { upkeep.note(["split": done.merged, "taken": done.left]) }
            upkeep.report = done.report
            upkeep.last = nil
            upkeep.lib?.past.refresh()
        }
        return true
    }

    private func write(_ plan: [String: Any], _ finish: @escaping @MainActor (Upkeep, String) -> Void) {
        guard let lib, !busy else { return }
        guard !lib.previews || library != LibraryRefresh.home else { return }
        guard FileManager.default.isExecutableFile(atPath: program.path) else {
            lib.message = Edition.missing
            return
        }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("nu-crate-files-\(UUID().uuidString).json")
        guard let bytes = try? JSONSerialization.data(withJSONObject: plan),
              FileManager.default.createFile(atPath: file.path, contents: bytes, attributes: [.posixPermissions: 0o600]) else {
            lib.message = "The changes could not be saved. Check the available disk space."
            return
        }
        writing = "Checking on a copy"
        lib.message = ""
        let task = Process(), out = Pipe.sealed
        task.executableURL = program
        task.arguments = words + [file.path, "--library", library.path] + (backups.map { ["--backups", $0.path] } ?? [])
        task.qualityOfService = .userInitiated
        task.standardOutput = out
        task.standardError = FileHandle.nullDevice
        let stages = ["rehearse": "Checking on a copy", "backup": "Making a backup", "write": "Writing to Rekordbox"]
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            var events = [[String: Any]](), rest = Data()
            do {
                try task.run()
                while true {
                    let part = out.fileHandleForReading.availableData
                    if part.isEmpty { break }
                    rest.append(part)
                    while let end = rest.firstIndex(of: 10) {
                        if let event = (try? JSONSerialization.jsonObject(with: rest[rest.startIndex..<end])) as? [String: Any] {
                            events.append(event)
                            if let stage = (event["stage"] as? String).flatMap({ stages[$0] }) { DispatchQueue.main.async { self?.writing = stage } }
                        }
                        rest = Data(rest[rest.index(after: end)...])
                    }
                }
                task.waitUntilExit()
            } catch {}
            try? FileManager.default.removeItem(at: file)
            let end = events.last, failure = LibraryBridge.failure(events.map { ($0["event"] as? String ?? "", $0["stage"] as? String) }, end?["reason"] as? String)
            let kind = end?["event"] as? String ?? "", reason = end?["reason"] as? String, receipt = end?["receipt"] as? String
            DispatchQueue.main.async {
                guard let self, let lib = self.lib else { return }
                self.writing = nil
                if kind == "done", let receipt {
                    let undoing = plan["undo"] != nil
                    finish(self, receipt)
                    lib.hint(undoing ? "Undone in Rekordbox." : (self.last?.title ?? "Written") + ". ⌘Z undoes it.")
                } else if kind == "refused", let reason { lib.message = reason } else {
                    lib.message = failure
                }
            }
        }
    }
}

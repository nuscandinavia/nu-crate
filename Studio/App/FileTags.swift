import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_studio_filetags")
private func studioFileTags(_ folder: UnsafePointer<UInt8>?, _ count: Int, _ request: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutableRawPointer?
@_silgen_name("nu_studio_artwork_release")
private func studioFileTagsRelease(_ bytes: UnsafeMutableRawPointer, _ size: Int)
@_silgen_name("nu_loud_key")
private func studioLoudKey(_ path: UnsafePointer<UInt8>, _ length: Int, _ size: UInt64, _ changed: Double) -> UInt64
@_silgen_name("nu_loud_keep")
private func studioLoudKeep(_ key: UInt64, _ level: Double, _ peak: Double)

@MainActor final class FileTags: ObservableObject {
    nonisolated static let key = "studio.fileTags", notes = "studio.fileTags.key"
    nonisolated static let defaultOn = true
    nonisolated static var on: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? defaultOn }
    nonisolated static var keys: Bool { UserDefaults.standard.object(forKey: notes) as? Bool ?? true }

    typealias Values = [String: String]
    struct Job: Equatable {
        enum Kind: String { case write = "Writing metadata", read = "Reading metadata", undo = "Restoring metadata" }
        var kind = Kind.write, total = 0, done = 0
        var place: String { "\(min(done + 1, total).formatted()) of \(total.formatted())" }
        var part: Double { total == 0 ? 0 : Double(done) / Double(total) }
    }
    private struct Open: Decodable, Sendable {
        var was: Values, want: Values?, path: String?, fault: Int
        var data: [String: Any] { ["was": was, "want": want ?? [:], "path": path ?? "", "fault": fault] }
        func adding(_ next: Open) -> Open {
            guard path == next.path, let want, let later = next.want else { return next }
            return Open(was: was.merging(next.was) { first, _ in first }, want: want.merging(later) { _, last in last }, path: path, fault: fault)
        }
    }
    private struct Reply: Decodable, Sendable {
        struct Failure: Decodable, Sendable { let uuid, path: String, fault: Int?, reason: String? }
        struct Found: Decodable, Sendable { let uuid: String, set: Values }
        var changed: [String]?, failed: [Failure]?, songs: [Found]?, evidence: Bool?, facts: [String: Values]?
    }
    private struct Turn {
        let id: String, step: String?, kind: Job.Kind
        var snapshot: Song?, includeKey = true
    }
    nonisolated private static let later: Set<Int> = [1, 4, 5, 7, 8, 9, 10]
    nonisolated private static let stopped = 8, large = 12

    let folder: URL
    private let allowed: @Sendable (String) -> Bool
    private let queue = DispatchQueue(label: "local.nucrate.filetags", qos: .utility)
    @Published private(set) var job: Job?
    @Published private(set) var waiting = 0
    private var open = [String: Open](), faults = [String: Int](), facts = [String: [String: Values]]()
    private var line = [Turn](), failures = [(String, String)](), changed = 0
    private var runner: Task<Void, Never>?, active = false, watch = [(NotificationCenter, NSObjectProtocol)](), tried = Date.distantPast
    private var taken = [String: (from: Values, to: Values)](), quiet = false, hurry = 0, asked: (kind: Job.Kind, step: String?)?, silent = false
    private weak var home: Library?
    private(set) var written = 0
    var busy: Bool { runner != nil }

    init(folder: URL = studioURL("Data/filetags"), allowed: @escaping @Sendable (String) -> Bool = { _ in true }) {
        (self.folder, self.allowed) = (folder, allowed)
    }
    deinit { watch.forEach { $0.removeObserver($1) } }

    static func values(_ song: Song) -> Values {
        ["title": song.unnamed ? "" : song.title, "artist": song.artist, "genre": song.genre, "key": CueKernel.label(song.key),
         "released": String(song.released.prefix(10)), "comment": song.comment ?? ""].merging(song.fileTags) { a, _ in a }.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
    }
    private func note(_ uuids: [String]) {
        let request = uuids.compactMap { id in open[id].map { ["uuid": id, "pending": $0.data] as [String: Any] } }
        guard !request.isEmpty else { return }
        queue.async { [folder] in _ = Self.call(folder, ["do": "note", "songs": request]) }
    }

    func follow(_ changes: [Revision], in lib: Library) {
        guard Self.on, !quiet else { return }
        let news = changes.compactMap { change -> Song? in
            let was = Self.values(change.original), now = Self.values(change.proposed)
            guard was != now, allowed(change.proposed.path) else { return nil }
            if change.action == "Undo", let last = taken[change.proposed.id], last.to == was, last.from == now {
                taken[change.proposed.id] = nil
                return nil
            }
            let song = change.proposed
            let want = now.filter { $0.value != was[$0.key] && ($0.key != "key" || Self.keys) }
            guard !want.isEmpty else { return nil }
            let edit = Open(was: was.filter { want[$0.key] != nil }, want: want, path: song.path, fault: 0)
            open[song.uuid] = open[song.uuid]?.adding(edit) ?? edit
            return song
        }
        guard !news.isEmpty else { return }
        note(news.map(\.uuid))
        add(news.map { Turn(id: $0.id, step: nil, kind: .write) }, in: lib)
    }

    func write(_ ids: [String], in lib: Library) {
        guard Self.on else { lib.hint("File writing is off."); return }
        let ids = ids.filter { id in lib.tracks[id].map { allowed($0.path) } == true }
        guard !ids.isEmpty else { return }
        let step = UUID().uuidString
        asked = (.write, step)
        lib.pushFiles(step, ids)
        let keys = Self.keys
        add(ids.map { Turn(id: $0, step: step, kind: .write, snapshot: lib.tracks[$0], includeKey: keys) }, in: lib)
    }

    func undo(_ step: String, _ ids: [String], in lib: Library) {
        line.removeAll { $0.step == step }
        (asked, changed, job) = ((.undo, nil), 0, nil)
        add(ids.map { Turn(id: $0, step: step, kind: .undo) }, in: lib)
    }

    func reload(_ ids: [String], in lib: Library) {
        guard runner == nil else {
            lib.hint("Metadata is still being written. Try again in a moment.")
            return
        }
        let songs = ids.compactMap { lib.tracks[$0] }.filter { allowed($0.path) }
        guard !songs.isEmpty else { return }
        job = songs.count >= Self.large ? Job(kind: .read, total: songs.count) : nil
        runner = Task { [weak self, weak lib] in
            var set = [String: Values](), missed = [(String, String)](), at = 0
            while let self, lib != nil, at < songs.count, !Task.isCancelled {
                let part = songs[at..<min(at + 40, songs.count)]
                let reply = await self.send("reload", part.map { song in
                    ["uuid": song.uuid, "path": song.path,
                     "now": Self.values(song).merging(["rating": "\(song.rating)", "year": song.shownYear.map(String.init) ?? ""]) { $1 }]
                })
                let names = Dictionary(part.map { ($0.uuid, $0.id) }) { a, _ in a }
                for found in reply?.songs ?? [] { if let id = names[found.uuid] { set[id] = found.set } }
                missed += (reply?.failed ?? []).map { ($0.path, $0.reason ?? "") }
                at += part.count
                self.job?.done = at
            }
            guard let self, let lib else { return }
            self.job = nil
            self.runner = nil
            if Task.isCancelled { lib.hint("Stopped. Nothing was changed.") } else { self.take(set, missed, songs, in: lib) }
            self.pump(lib)
        }
    }

    private func take(_ found: [String: Values], _ missed: [(String, String)], _ songs: [Song], in lib: Library) {
        var set = [String: Values](), conflict = false
        for old in songs {
            guard let fields = found[old.id], !fields.isEmpty else { continue }
            guard let current = lib.tracks[old.id], current.uuid == old.uuid, current.path == old.path else {
                conflict = true
                continue
            }
            let safe = fields.filter { name, _ in
                if name == "year" || name == "released" { return current.year == old.year && current.released == old.released }
                let group = EditGroup(rawValue: name) ?? EditGroup.further.first { $0.file == name }
                return group?.same(old, current) == true
            }
            if safe.count != fields.count { conflict = true }
            if !safe.isEmpty { set[old.id] = safe }
        }
        let ids = lib.catalog.tracks.map(\.id).filter { set[$0] != nil }, before = lib.history.count
        let was = ids.compactMap { id in lib.tracks[id].map { (id, Self.values($0)) } }
        quiet = true
        OwnWords.genres(lib)
        lib.patchInfo(ids: ids) { song in
            guard let new = set[song.id] else { return }
            if let title = new["title"] { song.title = title }
            if let artist = new["artist"] { song.artist = artist }
            if let genre = new["genre"] { TrackPalette.setGenre(OwnWords.genre(genre), on: &song) }
            if let key = new["key"] { song.key = CueKernel.label(key) }
            if let released = new["released"] { song.released = released }
            if let comment = new["comment"] { song.comment = comment }
            if let rating = new["rating"].flatMap(Int.init) { song.rating = rating }
            song.takeFurther(new)
        }
        quiet = false
        for (id, from) in was {
            guard let song = lib.tracks[id] else { continue }
            let to = Self.values(song)
            if to != from { taken[id] = (from, to) }
            guard var row = open[song.uuid], row.path == song.path, let wanted = row.want else { continue }
            let kept = wanted.filter { from[$0.key] == to[$0.key] }
            if kept.isEmpty {
                open[song.uuid] = nil
                faults[song.uuid] = nil
                queue.async { [folder] in _ = Self.call(folder, ["do": "close", "songs": [["uuid": song.uuid, "path": ""]]]) }
            } else if kept.count != wanted.count {
                row.want = kept
                row.was = row.was.filter { kept[$0.key] != nil }
                row.fault = faults[song.uuid] ?? 0
                open[song.uuid] = row
                note([song.uuid])
            }
        }
        count()
        let changed = lib.history.count - before
        if let first = missed.first {
            lib.hint("The metadata of " + Self.name(first.0, missed.count) + " could not be read. " + first.1)
        } else if conflict {
            lib.hint("Some metadata was skipped to protect newer changes.")
        } else if changed == 0 {
            lib.hint(songs.count == 1 ? "The track already has the metadata of its file." : "The tracks already have the metadata of their files.")
        } else {
            lib.hint("Metadata reloaded for " + trackCount(changed) + ".")
        }
    }

    func stop(in lib: Library) {
        guard job != nil else { return }
        if job?.kind == .read { runner?.cancel(); return }
        let left = Set(line.map(\.id)).count, edits = line.filter { $0.step == nil }.compactMap { lib.tracks[$0.id] }
        line = []
        silent = true
        close(edits.map { ($0.uuid, "", Self.stopped) })
        lib.hint(edits.isEmpty ? "Stopped. \(trackCount(left)) not changed." : "Stopped. \(trackCount(edits.count)) still to write. See Settings › Library › Files and backups.")
    }

    func resume(in lib: Library) {
        home = lib
        if watch.isEmpty {
            for (center, name, pause) in [(NSWorkspace.shared.notificationCenter, NSWorkspace.didMountNotification, 0.0), (.default, NSApplication.didBecomeActiveNotification, 600)] {
                watch.append((center, center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated {
                        if let self, let lib = self.home, !self.open.isEmpty, Date().timeIntervalSince(self.tried) > pause { self.retry(lib) }
                    }
                }))
            }
        }
        guard ["pending.json", "busy"].contains(where: { FileManager.default.fileExists(atPath: folder.appendingPathComponent($0).path) }) else { return }
        Task { [weak lib] in
            let book: [String: Open]? = await withCheckedContinuation { done in
                queue.async { [folder] in done.resume(returning: Self.call(folder, ["do": "open"]).flatMap { try? JSONDecoder().decode([String: Open].self, from: $0) }) }
            }
            guard let lib, let book else { return }
            let known = Set(lib.catalog.tracks.map(\.uuid))
            for (uuid, row) in book where open[uuid] == nil && known.contains(uuid) { (open[uuid], faults[uuid]) = (row, row.fault) }
            close(book.keys.filter { !known.contains($0) }.map { ($0, "", 0) })
            count()
            retry(lib)
        }
    }

    func again(in lib: Library) {
        guard Self.on else { return }
        for (uuid, fault) in faults where fault == Self.stopped { faults[uuid] = 0 }
        asked = (.write, nil)
        retry(lib, silent: false)
        if runner == nil { asked = nil }
    }

    private func retry(_ lib: Library, silent: Bool = true) {
        guard Self.on else { return }
        tried = Date()
        let queued = Set(line.map(\.id))
        let list = lib.catalog.tracks.filter { open[$0.uuid] != nil && faults[$0.uuid] != Self.stopped && !queued.contains($0.id) }
        add(list.map { Turn(id: $0.id, step: nil, kind: .write) }, in: lib, silent: silent)
    }

    private func add(_ list: [Turn], in lib: Library, silent: Bool = false) {
        home = lib
        guard !list.isEmpty else { return }
        if !silent { self.silent = false } else if runner == nil { self.silent = true }
        if list[0].step == nil {
            let ids = Set(list.map(\.id))
            line.removeAll { $0.step == nil && ids.contains($0.id) }
        }
        line += list
        gauge()
        pump(lib)
    }
    private func gauge() {
        guard job?.kind != .read else { return }
        if job == nil, line.count >= Self.large { job = Job(kind: line[line.count - 1].kind) }
        job?.total = (job?.done ?? 0) + line.count + (active ? 1 : 0)
    }

    private func pump(_ lib: Library) {
        guard runner == nil, !line.isEmpty else { return }
        gauge()
        runner = Task { [weak self, weak lib] in
            var settled = [(String, String, Int)]()
            while let self, let lib, !self.line.isEmpty {
                guard let at = self.line.firstIndex(where: { !Analyses.shared.reads($0.id) }) else {
                    try? await Task.sleep(for: .milliseconds(400))
                    continue
                }
                let next = self.line.remove(at: at)
                self.active = true
                if let row = await self.settle(next, lib) { settled.append(row) }
                self.active = false
                self.job?.done += 1
                if settled.count >= max(25, self.line.count / 10) {
                    self.close(settled)
                    settled = []
                }
            }
            guard let self else { return }
            self.close(settled)
            (self.runner, self.job, self.facts) = (nil, nil, [:])
            if let lib { self.report(lib) }
        }
    }

    private func settle(_ next: Turn, _ lib: Library) async -> (String, String, Int)? {
        if let step = next.step, next.kind == .write, facts[step] == nil {
            let ids = [next.id] + line.filter { $0.step == step }.map(\.id)
            facts[step] = await send("facts", ids.map { ["uuid": $0] }, more: ["catalog": lib.data.appendingPathComponent("catalog.json").path])?.facts ?? [:]
        }
        guard let song = lib.tracks[next.id], allowed(song.path) else { return nil }
        let before = next.kind == .undo ? nil : open[song.uuid]
        guard Self.on else { return before == nil ? nil : (song.uuid, "", 10) }
        guard next.step != nil || before != nil else { return nil }
        if let snapshot = next.snapshot, snapshot.uuid != song.uuid || snapshot.path != song.path || snapshot.tempo != song.tempo || Self.values(snapshot) != Self.values(song) {
            failures.append((song.path, reason(9, song.path)))
            return nil
        }
        var now = Self.values(song)
        let keys = next.includeKey && Self.keys
        if !keys { now["key"] = nil }
        let was = now.merging(before?.was ?? [:]) { _, old in old }
        var wish: [String: Any] = ["uuid": song.uuid, "path": song.path, "was": was, "now": now,
                                   "proof": folder.deletingLastPathComponent().appendingPathComponent("analysis/proof/\(song.id).json").path]
        if let step = next.step, next.kind == .write {
            (wish["fill"], wish["exact"]) = fill(song, facts[step]?[song.id] ?? [:], lib, keys: keys)
        }
        if next.step == nil { wish["pending"] = before?.data }
        if before != nil { open[song.uuid] = nil }
        let reply = await send(next.kind == .undo ? "undo" : "write", [wish], more: ["step": next.step ?? ""])
        let failure = reply?.failed?.first, fault = reply == nil ? 7 : failure?.fault ?? 0
        if reply?.changed?.isEmpty == false {
            written += 1
            if asked?.kind != .undo || next.kind == .undo { changed += 1 }
        }
        if fault > 0 {
            failures.append((song.path, reason(fault, song.path)))
            if let before, Self.later.contains(fault) {
                if let newer = open[song.uuid] {
                    open[song.uuid] = before.adding(newer)
                    note([song.uuid])
                } else { open[song.uuid] = before }
                faults[song.uuid] = fault
                count()
                return (song.uuid, song.path, fault)
            }
        }
        count()
        return before == nil || open[song.uuid] != nil ? nil : (song.uuid, song.path, 0)
    }

    private func fill(_ song: Song, _ facts: Values, _ lib: Library, keys: Bool) -> (Values, [String]) {
        let now = Self.values(song), first = lib.original[song.id].map(Self.values) ?? now
        var all = facts.merging(now) { $1 }
        if !keys { all["key"] = nil }
        if song.tempo > 0 { all["bpm"] = String(format: "%.2f", song.tempo).replacingOccurrences(of: #"\.?0+$"#, with: "", options: .regularExpression) }
        all = all.filter { !$0.value.isEmpty }
        return (all, all.keys.filter { first[$0] != nil && first[$0] != all[$0] })
    }

    private func count() {
        let now = faults.values.filter { $0 > 0 }.count
        if waiting != now { waiting = now }
    }

    private func close(_ rows: [(String, String, Int)]) {
        let rows = rows.filter { $0.2 > 0 || open[$0.0] == nil }
        guard !rows.isEmpty else { return }
        for row in rows { faults[row.0] = row.2 > 0 ? row.2 : nil }
        count()
        let songs = rows.map { ["uuid": $0.0, "path": $0.1, "fault": $0.2] as [String: Any] }
        let file = home?.data.appendingPathComponent("intervals.json")
        queue.async { [folder, weak home] in
            guard let data = Self.call(folder, ["do": "close", "songs": songs]), let file,
                  (try? JSONDecoder().decode(Reply.self, from: data))?.evidence == true else { return }
            let evidence = StudioEvidence(url: file)
            Task { @MainActor in home?.renew(evidence) }
        }
    }

    private func send(_ act: String, _ songs: [[String: Any]], more: [String: Any] = [:]) async -> Reply? {
        guard let body = try? JSONSerialization.data(withJSONObject: more.merging(["do": act, "songs": songs]) { $1 }) else { return nil }
        return await withCheckedContinuation { done in
            queue.async { [folder] in
                let sounds = act == "write" || act == "undo" ? songs.compactMap { $0["path"] as? String }.compactMap { path in Loudness.known(URL(fileURLWithPath: path)).map { (path, $0) } } : []
                if (act == "write" || act == "undo"), let row = songs.first,
                   !Self.on || (!Self.keys && (row["now"] as? Values)?["key"] != nil) {
                    let failed = Reply.Failure(uuid: row["uuid"] as? String ?? "", path: row["path"] as? String ?? "", fault: 10, reason: nil)
                    return done.resume(returning: Reply(failed: [failed]))
                }
                let reply = Self.call(folder, body).flatMap { try? JSONDecoder().decode(Reply.self, from: $0) }
                if reply?.changed?.isEmpty == false { for (path, sound) in sounds { Self.keep(sound, URL(fileURLWithPath: path)) } }
                done.resume(returning: reply)
            }
        }
    }
    nonisolated private static func call(_ folder: URL, _ request: [String: Any]) -> Data? {
        (try? JSONSerialization.data(withJSONObject: request)).flatMap { call(folder, $0) }
    }
    nonisolated private static func call(_ folder: URL, _ request: Data) -> Data? {
        var path = folder.path, size = 0
        let raw = path.withUTF8 { at in
            request.withUnsafeBytes { studioFileTags(at.baseAddress, at.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        }
        guard let raw else { return nil }
        defer { studioFileTagsRelease(raw, size) }
        return Data(bytes: raw, count: size)
    }
    nonisolated private static func keep(_ sound: Loudness, _ url: URL) {
        guard Loudness.known(url) == nil, let stamp = try? url.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey]), let size = stamp.fileSize, let changed = stamp.contentModificationDate else { return }
        var path = url.path
        path.withUTF8 { bytes in
            guard let base = bytes.baseAddress else { return }
            studioLoudKeep(studioLoudKey(base, bytes.count, UInt64(size), changed.timeIntervalSince1970), sound.level, sound.peak)
        }
    }

    private func reason(_ fault: Int, _ path: String) -> String {
        let parts = path.split(separator: "/")
        if fault == 1, parts.count > 2, parts[0] == "Volumes", !FileManager.default.fileExists(atPath: "/Volumes/" + parts[1]) {
            return "The drive “\(parts[1])” is not connected."
        }
        if fault == 8 { return "The metadata undo history is damaged or uses a different format." }
        if fault == 9 { return "Review the track’s metadata before writing it to the file." }
        if fault == 10 { return "Check the file writing settings and try again." }
        return fault == 2 ? "NU CRATE cannot write metadata into this kind of file." : (Covers.Fault(rawValue: fault) ?? .disk).reason
    }
    private static func name(_ path: String, _ count: Int) -> String {
        count == 1 ? "“" + URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent + "”" : "\(count.formatted()) tracks"
    }

    private func report(_ lib: Library) {
        defer { (failures, changed, asked, silent) = ([], 0, nil, false) }
        if let step = asked?.step, changed == 0 { lib.dropFiles(step) }
        hurry = faults.values.contains(5) ? hurry + 1 : 0
        if (1...5).contains(hurry) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 30 * Double(hurry)) { [weak self, weak lib] in if let self, let lib, self.faults.values.contains(5) { self.retry(lib) } }
        }
        guard !silent else { return }
        if let first = failures.first {
            lib.hint("The metadata could not be saved in " + Self.name(first.0, failures.count) + ". " + first.1)
        } else if let asked {
            let files = changed == 1 ? "1 file." : "\(changed.formatted()) files."
            lib.hint(asked.kind == .undo ? "The earlier metadata is back in " + files : changed == 0 ? "The files already have this metadata." : "Metadata written to " + files)
        }
    }
}

struct FileTagsStatus: View {
    let lib: Library
    @ObservedObject var tags: FileTags

    var body: some View {
        if let job = tags.job {
            HStack(spacing: 0) {
                HStack(spacing: 9) {
                    AnalysisRing(value: job.part)
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 9) { Text(job.kind.rawValue); place(job) }.fixedSize()
                        place(job).fixedSize()
                    }
                }.font(.system(size: 13)).padding(.leading, 12).padding(.trailing, 4).frame(height: 32)
                    .accessibilityElement(children: .ignore).accessibilityLabel(job.kind.rawValue).accessibilityValue(job.place)
                Button { tags.stop(in: lib) } label: {
                    Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.secondary)
                        .frame(width: 30, height: 32).contentShape(Rectangle())
                }.help("Stop").accessibilityLabel("Stop " + job.kind.rawValue.lowercased())
            }.overlay(Capsule(style: .circular).strokeBorder(Color(white: 0.26)).allowsHitTesting(false))
        }
    }

    private func place(_ job: FileTags.Job) -> some View { Text(job.place).monospacedDigit().foregroundStyle(Theme.tertiary) }
}

struct SettingsFiles: View, SettingsPane {
    let lib: Library
    @ObservedObject var tags: FileTags
    @AppStorage(FileTags.key) private var on = FileTags.defaultOn
    @AppStorage(FileTags.notes) private var keys = true

    var body: some View {
        heading("Track files")
        check("Write edits into the files", $on)
        check("Write the key too", $keys).disabled(!on).opacity(on ? 1 : 0.5)
        note("Metadata changes go straight into the track file. The audio stays the same. Press ⌘Z to undo. Cover changes are written to supported files even when this is off.")
        if tags.waiting > 0 {
            row(tags.waiting == 1 ? "1 file still waits for its metadata" : "\(tags.waiting.formatted()) files still wait for their metadata", spoken: true) {
                Button { tags.again(in: lib) } label: { Text("Try again").outline() }.disabled(tags.busy || !on)
            }
        }
    }
}

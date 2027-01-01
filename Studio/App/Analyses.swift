import SwiftUI
import StudioKit

enum StemModel: String, CaseIterable, Identifiable, Codable {
    case demucs, spleeter
    static let key = "studio.analysis.stems"
    var id: String { rawValue }
    var name: String { self == .spleeter ? "Spleeter" : "Demucs" }
    var trade: String { self == .demucs ? "Slow, high quality" : "Fast, low quality" }
    var symbol: String { self == .demucs ? "waveform.badge.magnifyingglass" : "bolt" }
    var missing: String? { AnalysisEngine.missing(self) }
    static var current: StemModel { UserDefaults.standard.string(forKey: key).flatMap(Self.init) ?? usual }
    static var usual: StemModel { demucs.missing != nil ? .spleeter : .demucs }
}

enum AnalysisSettings {
    static let enabled = "studio.analysis"
    static let grid = "studio.analysis.grid"
    static let key = "studio.analysis.key"
    static let hot = "studio.analysis.hot"
    static let memory = "studio.analysis.memory"
    static let auto = "studio.analysis.auto"
    static let ask = "studio.analysis.ask"

    static func on(_ key: String) -> Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? (key != auto && key != ask) }
}

struct AnalysisParts: Codable, Equatable {
    var grid = true, hot = true, memory = true
    var any: Bool { grid || hot || memory }
    static var chosen: AnalysisParts {
        .init(grid: AnalysisSettings.on(AnalysisSettings.grid), hot: AnalysisSettings.on(AnalysisSettings.hot),
              memory: AnalysisSettings.on(AnalysisSettings.memory))
    }
}

struct AnalysisResult: Identifiable, Codable {
    let original, proposed: Song
    let profile: String
    let model: StemModel
    let date: Date
    let notes: [String]
    var parts = AnalysisParts()
    var personal = ["G"]
    var why: [String]?
    var told: String?
    var ready: Bool?
    var quiet: Bool?
    var lost: CueLoss?
    var id: String { original.id }
}

struct AnalysisEngine: Decodable {
    let schema: Int
    struct Program: Decodable { let name: String }
    let program: Program?
    let python, driver: String?
    let profile: String
    let modules: [String]?
    let shared: [String]
    let models: [String: [String]]

    static let file = studioURL("Analyse/engine.json")
    static let included = access(file.path, F_OK) == 0
    static let absent = included ? nil : "Analysis is not part of this build."
    static func missing(_ model: StemModel) -> String? {
        if let absent { return absent }
        guard let data = try? Data(contentsOf: file) else { return Edition.missing }
        guard let engine = try? JSONDecoder().decode(Self.self, from: data), engine.schema == 1 else {
            return Edition.missing
        }
        func here(_ paths: [String]) -> Bool { paths.allSatisfy { access(studioURL($0).path, F_OK) == 0 } }
        let program = engine.program.map { access(studioHelper("Kernel/target/release/" + $0.name).path, X_OK) == 0 } ?? (engine.python != nil && engine.driver != nil)
        if !program || !here([engine.python, engine.driver, engine.profile].compactMap { $0 } + (engine.modules ?? [])) { return Edition.missing }
        guard let files = engine.models[model.rawValue], here(files) else { return "\(model.name) is not installed." }
        return here(engine.shared) ? nil : Edition.missing
    }
}

private struct AnalysisJob: Encodable {
    struct Grid: Encodable {
        let bpm, first: Double, hot: [String: Double]
        init(_ song: Song) { (bpm, first, hot) = (song.bpm, song.first, song.hot) }
    }
    struct Step: Encodable { let action: String, before, after: Grid }
    struct Track: Encodable { let id, uuid, path, artist, title, genre: String; let bpm, first: Double; let hot: [String: Double], memory: [Double], story: [Step], gridless, locked: Bool, range: [Int]? }
    let schema = 1
    let work, engine, profile, stems: String
    let parts: AnalysisParts
    let tracks: [Track]
}

private struct AnalysisJoin: Encodable {
    let tracks: [AnalysisJob.Track]
    let next: Bool
}

private struct AnalysisEvent: Decodable {
    let event: String
    let id, reason, stage: String?
    let progress, seconds: Double?
    let plan: CuePlan?
    let parts: AnalysisParts?
    let notes, personal, why: [String]?
    let told: String?
    let sure: Bool?
}

private struct AnalysisStore: Codable {
    var schema = 1
    let results: [AnalysisResult]
}

private struct AnalysisLessons: Codable {
    var schema = 1
    var seen = [String: Date]()
}

private extension CuePlan {
    init(_ song: Song) {
        self.init(bpm: song.bpm, first: song.first, hot: song.hot, memory: song.memory, pinkHot: song.pinkHot, pinkMemory: song.pinkMemory, beats: song.beats)
    }
}

@MainActor final class Analyses: ObservableObject {
    static let shared = Analyses()
    let keys = KeyFinder()
    @Published private(set) var waiting = [String]()
    @Published private(set) var current: String?
    @Published private(set) var progress = 0.0
    @Published private(set) var finished = 0
    @Published private(set) var total = 0
    @Published private(set) var results = [AnalysisResult]()
    @Published private(set) var failed = [String: String]()
    @Published var issue: String?
    @Published private(set) var active = false
    @Published private(set) var resting: String?
    var running: Bool { active || !waiting.isEmpty }
    var open: [AnalysisResult] { results.filter { $0.quiet != true } }
    func shows(_ id: String) -> Bool { !learning.contains(id) }
    func reads(_ id: String) -> Bool { batch.contains(id) }
    private var showing: Bool { (batch + waiting).contains(where: shows) }

    private let folder: URL?
    private let tool: URL
    private let batchLimit = 500
    private var batch = [String]()
    private var sent = [String: Song]()
    private var line: FileHandle?
    private var number = 0
    private var profile = "", model = StemModel.demucs, parts = AnalysisParts()
    private var joined = Set<String>()
    private var interruptions = [String]()
    private var flying = [(id: String, value: Double)]()
    private var stories = [String: [AnalysisJob.Step]]()
    private let feed = DispatchQueue(label: "local.nucrate.analysis.feed", qos: .utility)
    private var checked = false
    private var lessons = AnalysisLessons()
    private var learning = Set<String>()
    private var gridded = [String]()
    private var watching: Task<Void, Never>?
    private var writing: DispatchWorkItem?
    private let disk = DispatchQueue(label: "local.nucrate.analysis", qos: .utility)

    init(folder: URL? = CommandLine.arguments.contains("--preview") ? nil : studioURL("Data/analysis"),
         tool: URL = studioHelper("Kernel/target/release/studio_analyse")) {
        self.folder = folder
        self.tool = tool
        keys.changed = { [weak self] in self?.objectWillChange.send() }
        if let past, let data = try? Data(contentsOf: past), let saved = try? JSONDecoder().decode(AnalysisLessons.self, from: data), saved.schema == 1 { lessons = saved }
        guard let file, let data = try? Data(contentsOf: file) else { return }
        guard let saved = try? JSONDecoder().decode(AnalysisStore.self, from: data), saved.schema == 1 else {
            try? FileManager.default.moveItem(at: file, to: file.deletingPathExtension().appendingPathExtension("damaged"))
            return
        }
        results = saved.results
    }

    private var file: URL? { folder?.appendingPathComponent("results.json") }
    private var past: URL? { folder?.appendingPathComponent("lessons.json") }

    nonisolated static func average(for model: StemModel) -> Double? {
        let saved = UserDefaults.standard.array(forKey: "studio.analysis.seconds." + model.rawValue) as? [Double]
        return saved.flatMap { $0.count == 2 && $0[0] >= 3 ? $0[1] : nil }
    }

    private func measured(_ seconds: Double) {
        guard !CommandLine.arguments.contains("--preview"), seconds.isFinite, seconds > 0 else { return }
        let key = "studio.analysis.seconds." + model.rawValue
        let saved = UserDefaults.standard.array(forKey: key) as? [Double] ?? []
        let count = saved.count == 2 ? min(saved[0], 40) : 0, mean = saved.count == 2 ? saved[1] : 0
        UserDefaults.standard.set([count + 1, (mean * count + seconds) / (count + 1)], forKey: key)
    }

    func blocked(_ ids: [String], in lib: Library) -> String? {
        if let absent = AnalysisEngine.absent { return absent }
        if !AnalysisSettings.on(AnalysisSettings.enabled) { return "Local analysis is off in Settings › Analysis." }
        if !AnalysisParts.chosen.any {
            let bare = AnalysisSettings.on(AnalysisSettings.key) && ids.contains { lib.tracks[$0]?.key.isEmpty == true }
            return bare ? nil : "Beatgrid, hot cues and memory cues are off in Settings › Analysis."
        }
        if CueProfile.current == nil { return CueProfile.files.isEmpty ? "No cue profile is installed." : "The cue profile is damaged." }
        if let missing = StemModel.current.missing { return missing }
        let busy = Set(batch + waiting).subtracting(learning)
        let open = ids.compactMap { lib.tracks[$0] }.filter { !busy.contains($0.id) }
        if open.contains(where: { !$0.changing }) { return nil }
        return open.isEmpty ? "Already being analyzed." : "Tracks with several tempos keep their grid and cues."
    }

    func start(_ ids: [String], in lib: Library) {
        settle(in: lib)
        if let reason = blocked(ids, in: lib) {
            issue = reason
            return
        }
        keys.fill(ids, in: lib)
        guard AnalysisParts.chosen.any else { return }
        if !showing { finished = 0; total = 0 }
        issue = nil
        let known = learning.intersection(ids)
        if !known.isEmpty {
            learning.subtract(known)
            total += known.count
            advance()
        }
        total += enqueue(ids, lib)
    }

    @discardableResult private func enqueue(_ ids: [String], _ lib: Library) -> Int {
        var seen = Set(batch + waiting)
        let new = ids.filter { lib.tracks[$0]?.changing == false && seen.insert($0).inserted }
        guard !new.isEmpty else { return 0 }
        new.forEach { failed[$0] = nil }
        if line == nil {
            waiting += new
            launch(in: lib)
        } else if !join(new, in: lib) {
            waiting += new
        }
        return new.count
    }

    private func join(_ ids: [String], in lib: Library) -> Bool {
        guard let line, profile == CueProfile.current?.id, model == .current, parts == .chosen else { return false }
        let next = ids.count < batch.count + waiting.count
        guard ids.count <= batchLimit, next || waiting.isEmpty && batch.count + ids.count <= batchLimit else { return false }
        let songs = ids.compactMap { lib.tracks[$0] }
        story(ids, lib)
        guard var data = try? JSONEncoder().encode(AnalysisJoin(tracks: songs.map { row($0, lib) }, next: next)) else { return false }
        data.append(10)
        songs.forEach { sent[$0.id] = $0 }
        joined.formUnion(ids)
        batch += ids
        advance()
        feed.async { try? line.write(contentsOf: data) }
        return true
    }

    private func row(_ song: Song, _ lib: Library) -> AnalysisJob.Track {
        .init(id: song.id, uuid: song.uuid, path: song.path, artist: song.artist, title: song.title, genre: song.genre,
              bpm: song.bpm, first: song.first, hot: song.hot, memory: song.memory, story: stories[song.id] ?? [], gridless: song.gridless == true, locked: song.gridLocked == true,
              range: learning.contains(song.id) ? nil : TempoRange.pair)
    }

    private func story(_ ids: [String], _ lib: Library) {
        let chosen = Set(ids)
        stories = [:]
        for change in lib.history where chosen.contains(change.original.id) && lib.tracks[change.original.id]?.uuid == change.original.uuid {
            let (before, after) = (change.original, change.proposed)
            if before.bpm != after.bpm || before.first != after.first || before.hot != after.hot {
                stories[before.id, default: []].append(.init(action: change.action, before: .init(before), after: .init(after)))
            }
        }
    }

    func learn(in lib: Library) -> Bool {
        guard folder != nil, AnalysisEngine.included, AnalysisParts.chosen.hot || AnalysisParts.chosen.memory else { return false }
        settle(in: lib)
        var found = [String: Date]()
        for change in lib.history where teaches(change, lib) { found[change.original.id] = change.date }
        let busy = Set(batch + waiting)
        found = found.filter { id, date in
            guard (lessons.seen[id] ?? .distantPast) < date, !busy.contains(id),
                  let song = lib.tracks[id], !song.guarded, !CueKernel.acapella(song.title, song.path) else { return false }
            return blocked([id], in: lib) == nil
        }
        guard !found.isEmpty else { return false }
        lessons.seen.merge(found) { $1 }
        learning.formUnion(found.keys)
        save()
        enqueue(found.keys.sorted(), lib)
        return running
    }

    private func teaches(_ change: Revision, _ lib: Library) -> Bool {
        guard let now = lib.tracks[change.original.id], now.uuid == change.original.uuid else { return false }
        if let slot = change.standing(in: now) {
            return slot != "G" && now.hot[slot] != nil
        }
        return change.action == "Change BPM" && !bare(now) && now.bpm == change.proposed.bpm
            && MixKernel.doubled(change.original.bpm, change.proposed.bpm) != nil
    }

    func loaded(_ id: String, in lib: Library) {
        guard folder != nil else { return }
        settle(in: lib)
        guard AnalysisSettings.on(AnalysisSettings.auto), untouched(id, in: lib), blocked([id], in: lib) == nil else { return }
        start([id], in: lib)
    }
    func untouched(_ id: String, in lib: Library) -> Bool {
        guard let song = lib.tracks[id], bare(song), failed[id] == nil else { return false }
        guard !song.authored else { return false }
        return lib.original[id]?.sameLayout(song) == true
    }

    func cancel() {
        keys.cancel()
        number += 1
        hangUp()
        waiting = []
        batch = []
        joined = []
        interruptions = []
        sent = [:]
        flying = []
        learning.forEach { lessons.seen[$0] = nil }
        if !learning.isEmpty { save() }
        learning = []
        gridded = []
        (active, resting) = (false, nil)
        current = nil
        progress = 0
        finished = 0
        total = 0
        issue = nil
    }

    func use(_ ids: [String], in lib: Library) {
        let chosen = Set(ids)
        let picked = results.filter { chosen.contains($0.id) }
        let valid = picked.filter { fits($0, lib) }, quiet = picked.allSatisfy { $0.quiet == true }
        let groups = Dictionary(grouping: valid, by: action)
        var refused = Set<String>()
        if groups.count > 1 {
            refused.formUnion(apply(valid, "Analyze", lib, quiet))
        } else if let (name, list) = groups.first {
            refused.formUnion(apply(list, name, lib, quiet))
        }
        results.removeAll { chosen.contains($0.id) && !refused.contains($0.id) }
        let judged = EditReviews.shared.judged
        SecondOpinion.analyzed(valid.filter { !refused.contains($0.id) && !judged.contains($0.id) }, in: lib)
        if !quiet { issue = !refused.isEmpty ? "Stop the deck before new cues are used." :
            valid.count < picked.count ? "Changed tracks were left out. Analyze them again." : nil }
        save()
    }

    func take(_ report: EditReviewReport, in lib: Library) {
        let asks = AnalysisSettings.on(AnalysisSettings.ask)
        let answers = Dictionary(report.tracks.filter { $0.fresh && !$0.stale && $0.astra != nil }.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var kept = [AnalysisResult](), used = [String]()
        for (n, result) in results.enumerated() where result.ready != true && !result.original.authored && fits(result, lib) {
            guard !result.proposed.changing, let answer = answers[result.id] else { continue }
            if answer.astra?.verdict == .agrees, answer.local?.verdict != .disagrees {
                if !asks || result.quiet == true || result.notes.isEmpty { used.append(result.id); results[n].ready = true }
            } else if !asks || result.quiet == true { kept.append(result) }
        }
        if !used.isEmpty { save(); flow(lib) }
        guard !kept.isEmpty else { return }
        discard(kept.map(\.id))
        kept.removeAll { $0.quiet == true }
        if used.isEmpty, !kept.isEmpty { lib.hint("\(kept.count == 1 ? kept[0].original.title : trackCount(kept.count)) kept \(kept.count == 1 ? "its" : "their") cues. The new ones were less sure.") }
    }

    private func flow(_ lib: Library) {
        let ready = results.filter { $0.ready == true }
        let stale = Set(ready.filter { !fits($0, lib) }.map(\.id))
        if !stale.isEmpty {
            results.removeAll { stale.contains($0.id) }
            stale.forEach { lessons.seen[$0] = nil }
            save()
        }
        let free = ready.filter { result in !stale.contains(result.id) && !lib.units.contains { $0.id == result.id && $0.playing } }
        for list in [free.filter { $0.quiet == true }, free.filter { $0.quiet != true }] where !list.isEmpty {
            use(list.map(\.id), in: lib)
            tell(list, lib)
        }
        guard watching == nil, results.contains(where: { $0.ready == true }) else { return }
        watching = Task { [weak self, weak lib] in
            try? await Task.sleep(for: .seconds(1))
            guard let self else { return }
            watching = nil
            if let lib { flow(lib) }
        }
    }

    private func tell(_ list: [AnalysisResult], _ lib: Library) {
        guard let first = list.first, first.quiet != true else { return }
        let why = list.count == 1 ? first.why?.first.map { $0 + " " } ?? "" : ""
        lib.hint("New cues on \(list.count == 1 ? first.proposed.title : trackCount(list.count)). \(why)⌘Z undoes it.")
    }

    func discard(_ ids: [String]) {
        let chosen = Set(ids)
        results.removeAll { chosen.contains($0.id) }
        ids.forEach { failed[$0] = nil }
        if results.isEmpty, failed.isEmpty { issue = nil }
        save()
    }

    private func bare(_ song: Song) -> Bool { song.hot.isEmpty && song.memory.isEmpty }

    private func fits(_ result: AnalysisResult, _ lib: Library) -> Bool {
        guard let song = lib.tracks[result.id] else { return false }
        if result.quiet == true && CueKernel.acapella(song.title, song.path) { return false }
        return song.uuid == result.original.uuid && song.stamp == result.original.stamp && !song.changing && song.authored == result.original.authored && song.following.sameLayout(result.original.following)
    }

    private func settle(in lib: Library) {
        guard !checked else { return }
        checked = true
        defer { flow(lib) }
        let kept = results.filter { fits($0, lib) }
        guard kept.count < results.count else { return }
        results = kept
        save()
    }

    private func save() {
        guard let folder, let file else { return }
        writing?.cancel()
        let store = AnalysisStore(results: results), lessons = lessons, past = past
        let job = DispatchWorkItem { [weak self] in
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
                try JSONEncoder().encode(store).write(to: file, options: .atomic)
                if let past, !lessons.seen.isEmpty { try JSONEncoder().encode(lessons).write(to: past, options: .atomic) }
            } catch {
                DispatchQueue.main.async { self?.issue = "Could not save the new cues. " + error.localizedDescription }
            }
        }
        writing = job
        disk.asyncAfter(deadline: .now() + 0.3, execute: job)
    }

    private func action(_ result: AnalysisResult) -> String {
        (result.parts.hot || result.parts.memory ? "Analyze" : "Analyze beatgrid") + (result.told.map { ", " + $0 } ?? "")
    }

    private func apply(_ list: [AnalysisResult], _ action: String, _ lib: Library, _ quiet: Bool) -> [String] {
        lib.applyCues(list.compactMap { result in
            lib.tracks[result.id].map { (result.id, CuePlan(proposal(CuePlan(result.proposed), result.parts, result.personal, for: $0))) }
        }, action: action, quiet: quiet, over: true)
    }

    func proposal(_ plan: CuePlan, _ parts: AnalysisParts, _ personal: [String], for song: Song) -> Song {
        let song = parts.hot ? song.lettered(CueLetters(plan.hot, bpm: plan.bpm)) : song
        var next = song
        if parts.grid {
            next.bpm = plan.bpm
            next.first = plan.first
            next.beats = plan.beats
        }
        if parts.hot {
            let own = Set(personal)
            next.hot = plan.hot.filter { !own.contains($0.key) }.merging(song.hot.filter { own.contains($0.key) }) { $1 }
            next.pinkHot = plan.pinkHot.filter { !own.contains($0) } + song.pinkHot.filter { own.contains($0) }
            for (slot, pink) in song.manualColors ?? [:] where next.hot[slot] != nil {
                next.pinkHot.removeAll { $0 == slot }
                if pink { next.pinkHot.append(slot) }
            }
        }
        if parts.memory {
            next.memory = plan.memory
            next.pinkMemory = plan.pinkMemory
        }
        next.follow()
        next.cueColors = song.cueColors?.carried(from: song.layout, to: next.layout, placed: true).saved
        next.carryLoops(from: song)
        return next
    }

    private func launch(in lib: Library) {
        guard let folder, let cue = CueProfile.current else {
            cancel()
            return
        }
        number += 1
        active = true
        let run = number
        batch = Array(waiting.prefix(batchLimit))
        waiting = Array(waiting.dropFirst(batchLimit))
        profile = cue.id
        model = .current
        parts = .chosen
        joined = []
        flying = []
        sent = Dictionary(batch.compactMap { lib.tracks[$0] }.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        story(batch, lib)
        let tracks = batch.compactMap { sent[$0] }.map { row($0, lib) }
        stories = [:]
        let job = AnalysisJob(work: folder.path, engine: studioURL("Analyse/engine.json").path,
                              profile: cue.file.path, stems: model.rawValue,
                              parts: parts, tracks: tracks)
        advance()
        let input = Pipe.sealed, output = Pipe.sealed, process = Process()
        process.executableURL = tool
        process.standardInput = input
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        if Stems.wanted { process.environment = ProcessInfo.processInfo.environment.merging(["NU_STEMS": "1"]) { $1 } }
        let writer = input.fileHandleForWriting
        _ = fcntl(writer.fileDescriptor, F_SETNOSIGPIPE, 1)
        do { try process.run() } catch {
            stop(run, "The analysis helper could not start.", lib)
            return
        }
        line = writer
        let feed = feed
        Task { [weak self] in
            let finish = await Task.detached(priority: .utility) { () -> String? in
                let begun = await withCheckedContinuation { begun in
                    feed.async {
                        guard let data = try? JSONEncoder().encode(job) else { return begun.resume(returning: false) }
                        begun.resume(returning: (try? writer.write(contentsOf: data + [10])) != nil)
                    }
                }
                guard begun else { return "The analysis helper could not start." }
                await self?.mind(run, lib)
                var end: String? = "The analysis stopped. Try again."
                do {
                    for try await text in output.fileHandleForReading.bytes.lines {
                        guard let event = try? JSONDecoder().decode(AnalysisEvent.self, from: Data(text.utf8)) else { continue }
                        if event.event == "done" { end = nil } else if event.event == "refused" { end = event.reason }
                        else { await self?.take(event, run, lib) }
                    }
                } catch {}
                return end
            }.value
            self?.stop(run, finish, lib)
        }
    }

    private func mind(_ run: Int, _ lib: Library) {
        Task { [weak self, weak lib] in
            var held = false
            while let self, let lib, run == self.number, let line = self.line {
                let playing = lib.units.contains { $0.playing }
                if playing != held {
                    held = playing
                    self.feed.async { try? line.write(contentsOf: Data("{\"hold\":\(playing)}\n".utf8)) }
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func take(_ event: AnalysisEvent, _ run: Int, _ lib: Library) {
        if run == number, event.event == "held" || event.event == "resumed" { resting = event.reason }
        guard run == number, let id = event.id, let place = batch.firstIndex(of: id) else { return }
        if event.event == "stage" {
            guard let value = event.progress else { return }
            if let known = flying.firstIndex(where: { $0.id == id }) { flying[known].value = value } else { flying.append((id, value)) }
            advance()
            return
        }
        batch.remove(at: place)
        joined.remove(id)
        interruptions = []
        Stems.shared.take()
        flying.removeAll { $0.id == id }
        let lesson = learning.remove(id) != nil
        if !lesson { finished += 1 }
        advance()
        if let seconds = event.seconds { measured(seconds) }
        guard let plan = event.plan, let parts = event.parts, var song = lib.tracks[id] else {
            if !lesson { failed[id] = event.reason ?? "The analysis stopped on this track." }
            return
        }
        let same = sent[id]?.sameLayout(song) == true
        if lesson, !same || event.why?.isEmpty != false || CueKernel.acapella(song.title, song.path) {
            if !same { lessons.seen[id] = nil }
            return
        }
        guard same || parts.grid else {
            failed[id] = "The beatgrid changed during the analysis."
            return
        }
        let own = event.personal ?? ["G"], notes = event.notes ?? [], sure = event.sure ?? notes.isEmpty
        let direct = same && plan.beats == nil && !song.authored && (bare(song) || (lesson || !AnalysisSettings.on(AnalysisSettings.ask)) && sure)
        if !direct, !lesson, parts.grid, song.gridless == true {
            guard lib.setGrid(id, plan), let now = lib.tracks[id] else {
                failed[id] = "Stop the deck and analyze again."
                return
            }
            song = now
            gridded.append(id)
            guard parts.hot || parts.memory else { return }
        }
        var result = AnalysisResult(original: song, proposed: proposal(plan, parts, own, for: song), profile: profile,
                                    model: model, date: Date(), notes: notes, parts: parts, personal: own, why: event.why, told: event.told, quiet: lesson ? true : nil)
        result.lost = lib.lost(song, result.proposed)
        if direct {
            results.removeAll { $0.id == id }
            if apply([result], action(result), lib, lesson).isEmpty {
                if lib.tracks[id]?.sameLayout(song) == false, total == 1 || result.told != nil { tell([result], lib) }
                SecondOpinion.analyzed([result], in: lib)
                save()
                return
            }
            result.ready = true
        } else if lesson, !CodexLink.on || CodexAsk.current == .manual { return }
        results.removeAll { $0.id == id }
        results.append(result)
        save()
        flow(lib)
    }

    private func advance() {
        let seen = flying.first { shows($0.id) }, next = seen?.id ?? batch.first(where: shows), value = seen?.value ?? 0
        if progress != value { progress = value }
        if current != next { current = next }
    }

    private func stop(_ run: Int, _ reason: String?, _ lib: Library) {
        guard run == number else { return }
        let started = line != nil
        hangUp()
        sent = [:]
        resting = nil
        if let reason, !batch.isEmpty {
            if started, interruptions.count < 2, let id = flying.first?.id ?? batch.first,
               interruptions.last != id || !flying.isEmpty {
                if interruptions.last == id {
                    if learning.remove(id) == nil { failed[id] = reason; finished += 1 }
                    batch.removeAll { $0 == id }
                }
                interruptions.append(id)
                waiting = batch + waiting
            } else {
                let pending = (batch + waiting).filter(shows)
                if !pending.isEmpty {
                    failed.merge(pending.map { ($0, reason) }) { _, new in new }
                    finished += pending.count
                    issue = reason
                }
                waiting = []
            }
        } else {
            waiting = batch.filter(joined.contains) + waiting
        }
        batch = []
        flying = []
        joined = []
        guard waiting.isEmpty else {
            launch(in: lib)
            return
        }
        interruptions = []
        learning = []
        if let first = gridded.first.flatMap({ lib.tracks[$0] }) {
            lib.hint("Beatgrid added to \(gridded.count == 1 ? first.title : trackCount(gridded.count)). \(gridded.count == 1 ? "Its" : "Their") cues stay.")
        }
        gridded = []
        (active, resting) = (false, nil)
        current = nil
        progress = 0
        EditReviews.shared.flush()
    }

    private func hangUp() {
        try? line?.close()
        line = nil
    }
}

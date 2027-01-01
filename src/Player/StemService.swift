import Combine
import Foundation

extension Pipe {
    static var sealed: Pipe {
        let pipe = Pipe()
        for end in [pipe.fileHandleForReading, pipe.fileHandleForWriting] { _ = fcntl(end.fileDescriptor, F_SETFD, FD_CLOEXEC) }
        return pipe
    }
}

enum StemEngine {
    static func missing() -> String? { AnalysisEngine.included ? StemModel.demucs.missing : "Stems are not part of this build." }
}

@MainActor final class Stems: ObservableObject {
    static let shared = Stems()
    nonisolated static let key = "studio.stems", limitKey = "studio.stemsLimit", aheadKey = "studio.stemsAhead"
    nonisolated static let limits = [5, 10, 20, 50, 100], standard = 5
    nonisolated static var wanted: Bool { UserDefaults.standard.bool(forKey:key) }
    nonisolated static var limit: Int {
        let saved = UserDefaults.standard.integer(forKey:limitKey)
        return limits.contains(saved) ? saved : standard
    }
    nonisolated static var ahead: Bool { UserDefaults.standard.object(forKey:aheadKey) as? Bool ?? true }

    struct Used: Equatable { var bytes = 0, songs = 0 }
    enum Making: Equatable { case waiting, making(Double), ready, failed(String) }

    @Published private(set) var on = false
    @Published private(set) var used = Used()
    @Published private(set) var waits = false
    @Published private(set) var problem: String?
    @Published private(set) var asked = [String: Making]()
    private(set) var making = 0, made = 0
    var next: (() -> [String])?
    var told: ((String) -> Void)?
    var turned: ((Bool) -> Void)? { didSet { turned?(on) } }
    var split: ((Int, StemPart) -> Void)?
    var map: ((Int, String) -> Void)?
    nonisolated static func partner(_ number: Int) -> Int { number.isMultiple(of:2) ? number - 1 : number + 1 }
    private(set) var folder: URL?
    private var tool: URL?
    private var engine = studioURL("Analyse/engine.json")
    private var decks = NSHashTable<StemDeck>.weakObjects()
    private var watching: NSObjectProtocol?
    private var line: FileHandle?
    private var process: Process?
    private var run = 0
    private var sentLimit = 0
    private var ahead = Set<String>()
    private var ticking: Timer?
    private var planning: Task<Void, Never>?
    private var mends = [String: (at: Date, count: Int)]()
    private static let tries = 8
    private let feed = DispatchQueue(label:"local.nucrate.stems.feed", qos:.utility)

    private init() {
        if !CommandLine.arguments.contains("--preview") {
            folder = studioURL("Data/stems")
            tool = studioHelper("Kernel/target/release/studio_stems")
        }
        on = Self.wanted
        watching = NotificationCenter.default.addObserver(forName:UserDefaults.didChangeNotification, object:nil, queue:.main) { [weak self] _ in
            MainActor.assumeIsolated { self?.look() }
        }
    }

    func use(folder: URL?, tool: URL?, engine: URL? = nil) {
        stop()
        (self.folder, self.tool) = (folder, tool)
        if let engine { self.engine = engine }
        measure()
    }

    func join(_ deck: StemDeck) { decks.add(deck) }
    func number(_ slot: Int) -> Int? { all.first { $0.slot == slot }?.number }
    private var all: [StemDeck] { decks.allObjects }

    private func look() {
        if on != Self.wanted { turn(Self.wanted) }
        guard on else { return }
        if sentLimit != 0, sentLimit != Self.limit { limit() }
        for deck in all { deck.push(quick:false) }
    }
    private func turn(_ now: Bool) {
        on = now
        turned?(now)
        problem = nil
        if now {
            measure()
        } else {
            if UserDefaults.standard.string(forKey:EQMode.key) == EQMode.stems.rawValue {
                UserDefaults.standard.set(EQMode.standard.rawValue, forKey:EQMode.key)
            }
            clearRequests()
            ahead = []
            stop()
        }
        for deck in all { deck.switched(now) }
        if now { plan() }
    }

    func arrived() {
        guard on else { return }
        problem = nil
        ahead = []
        for deck in all { deck.switched(true) }
        plan()
    }

    func want(_ deck: StemDeck) {
        guard on, !deck.path.isEmpty else { return }
        guard start() else { return deck.failed() }
        let at = deck.position
        deck.wanted(at:at)
        ahead.remove(deck.path)
        send(["do": "song", "path": deck.path, "rank": 0, "at": at, "cues": deck.cues])
        held()
        tick()
        plan()
    }
    private func held() {
        send(["do": "held", "paths": all.map(\.path).filter { !$0.isEmpty }])
    }
    private func tick() {
        guard ticking == nil else { return }
        let timer = Timer(timeInterval:0.5, repeats:true) { [weak self] _ in MainActor.assumeIsolated { self?.beat() } }
        RunLoop.main.add(timer, forMode:.common)
        ticking = timer
    }
    private func beat() {
        let busy = all.filter { if case .making = $0.stage { true } else { false } }
        busy.forEach { $0.check() }
        if busy.isEmpty {
            ticking?.invalidate()
            ticking = nil
        }
    }

    func prepare(_ paths: [String]) {
        guard on, !paths.isEmpty else { return }
        guard start() else { return }
        if making == 0 { clearRequests() }
        for path in Set(paths) where asked[path] == nil || failed(path) {
            update(path, .waiting)
            ahead.remove(path)
            send(["do": "song", "path": path, "rank": 1])
        }
        told?("Preparing stems for \(trackCount(making)).")
    }
    private func clearRequests() {
        (making, made) = (0, 0)
        asked = [:]
    }
    private func update(_ path: String, _ state: Making?) {
        func count(_ value: Making?, _ change: Int) {
            switch value {
            case .waiting, .making: making += change
            case .ready: made += change
            default: break
            }
        }
        count(asked[path], -1)
        count(state, 1)
        asked[path] = state
    }
    private func finish(_ path: String, _ state: Making) {
        let before = making
        update(path, state)
        guard before > 0, making == 0 else { return }
        let good = made, bad = asked.count - good
        told?(good == 0 ? "The stems could not be made." : bad == 0 ? "Stems are ready for \(trackCount(good))." : "Stems are ready for \(trackCount(good)), \(bad) could not be read.")
    }
    private func failed(_ path: String) -> Bool { if case .failed = asked[path] { true } else { false } }
    func cancel() {
        for (path, state) in asked {
            if state != .ready, !all.contains(where:{ $0.path == path }) { send(["do": "drop", "path": path]) }
        }
        clearRequests()
    }

    func plan() {
        planning?.cancel()
        guard on else { return }
        planning = Task { [weak self] in
            try? await Task.sleep(for:.seconds(1))
            guard !Task.isCancelled else { return }
            self?.replan()
        }
    }
    private func replan() {
        let decked = Set(all.map(\.path))
        let wanted = on && Self.ahead ? (next?() ?? []).filter { asked[$0] == nil && !decked.contains($0) } : []
        let list = Set(wanted)
        for path in ahead.subtracting(list) where asked[path] == nil && !decked.contains(path) { send(["do": "drop", "path": path]) }
        for path in wanted where !ahead.contains(path) && start() { send(["do": "song", "path": path, "rank": 2]) }
        ahead = list
    }

    func mend(_ path: String) {
        let last = mends[path], now = Date()
        guard last.map({ $0.count < Self.tries && now.timeIntervalSince($0.at) > 1 }) ?? true else { return }
        mends[path] = (now, (last?.count ?? 0) + 1)
        send(["do": "mend", "path": path])
    }
    func take() { if on, start() { send(["do": "take"]) } }

    func deleteAll() {
        planning?.cancel()
        if line != nil {
            send(["do": "delete"])
        } else if let folder {
            for file in (try? FileManager.default.contentsOfDirectory(at:folder, includingPropertiesForKeys:nil)) ?? [] {
                try? FileManager.default.removeItem(at:file)
            }
            used = Used()
        }
        clearRequests()
        ahead = []
        for deck in all { if case .making = deck.stage { deck.gone() } }
    }
    func measure() {
        guard line == nil, let folder else { return }
        Task { [weak self] in
            let found = await Task.detached(priority:.utility) {
                let files = (try? FileManager.default.contentsOfDirectory(at:folder, includingPropertiesForKeys:[.fileSizeKey])) ?? []
                let books = files.filter { $0.pathExtension == "stems" }
                return Used(bytes:books.reduce(0) { $0 + ((try? $1.resourceValues(forKeys:[.fileSizeKey]))?.fileSize ?? 0) }, songs:books.count)
            }.value
            guard let self, line == nil, used != found else { return }
            used = found
        }
    }

    private func limit() {
        sentLimit = Self.limit
        send(["do": "limit", "bytes": Self.limit * 1_000_000_000])
    }
    private func send(_ message: [String: Any]) {
        guard let line, let data = try? JSONSerialization.data(withJSONObject:message, options:.withoutEscapingSlashes) else { return }
        feed.async { try? line.write(contentsOf:data + [10]) }
    }
    private func start() -> Bool {
        if line != nil { return true }
        guard on, let folder, let tool else { return false }
        if let missing = StemEngine.missing() {
            if problem != missing { problem = missing }
            return false
        }
        run += 1
        let input = Pipe.sealed, output = Pipe.sealed, process = Process(), number = run
        process.executableURL = tool
        process.arguments = [engine.path, folder.path, folder.deletingLastPathComponent().appendingPathComponent("analysis/stems").path]
        process.standardInput = input
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        process.qualityOfService = .utility
        let writer = input.fileHandleForWriting
        _ = fcntl(writer.fileDescriptor, F_SETNOSIGPIPE, 1)
        do {
            try FileManager.default.createDirectory(at:folder, withIntermediateDirectories:true, attributes:[.posixPermissions: 0o700])
            var place = folder, values = URLResourceValues()
            values.isExcludedFromBackup = true
            try? place.setResourceValues(values)
            try process.run()
        } catch {
            problem = "Stem engine failed to start"
            return false
        }
        problem = nil
        (line, self.process) = (writer, process)
        limit()
        let reader = output.fileHandleForReading
        Task.detached(priority:.utility) { [weak self] in
            do {
                for try await text in reader.bytes.lines {
                    guard let event = try? JSONDecoder().decode(StemEvent.self, from:Data(text.utf8)) else { continue }
                    await self?.hear(event, number)
                }
            } catch {}
            await self?.ended(number)
        }
        return true
    }
    private func hear(_ event: StemEvent, _ number: Int) {
        guard number == run, on else { return }
        if let bytes = event.used {
            let next = Used(bytes:bytes, songs:event.songs ?? 0)
            if used != next { used = next }
        }
        if let waits = event.waits, self.waits != waits { self.waits = waits }
        if let why = event.stopped { problem = why }
        guard let path = event.song else { return }
        let decks = all.filter { $0.path == path }
        if let why = event.failed {
            decks.forEach { $0.failed() }
            if asked[path] != nil { finish(path, .failed(why)) }
        } else if event.gone == true {
            decks.forEach { $0.gone() }
            if asked[path] == .ready { update(path, nil) }
        } else if let book = event.book, let done = event.done, let count = event.all {
            decks.forEach { $0.progress(book, whole:done >= count) }
            if asked[path] != nil { finish(path, done >= count ? .ready : .making(Double(done) / Double(max(1, count)))) }
        }
    }
    private func ended(_ number: Int) {
        guard number == run else { return }
        stop()
        guard on else { return }
        for deck in all where !deck.path.isEmpty { deck.failed() }
        making = 0
        asked = asked.mapValues { $0 == .ready ? .ready : .failed("engine") }
        ahead = []
    }
    private func stop() {
        run += 1
        try? line?.close()
        (line, process, sentLimit) = (nil, nil, 0)
        waits = false
    }
}

private struct StemEvent: Decodable {
    let song, book, failed, stopped: String?
    let done, all, used, songs: Int?
    let gone, waits: Bool?
}

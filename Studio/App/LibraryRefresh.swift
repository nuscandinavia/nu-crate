import AppKit

/// Takes a new snapshot when the Rekordbox library has changed on disk.
@MainActor final class LibraryRefresh {
    nonisolated static let names = ["master.db", "master.db-wal"]
    private struct Source: Codable { let version: Int, files: [[Field]] }
    private enum Field: Codable, Equatable {
        case name(String), number(Int)
        init(from decoder: Decoder) throws {
            let value = try decoder.singleValueContainer()
            if let number = try? value.decode(Int.self) { self = .number(number) } else { self = .name(try value.decode(String.self)) }
        }
        func encode(to encoder: Encoder) throws {
            var value = encoder.singleValueContainer()
            switch self { case .name(let s): try value.encode(s); case .number(let n): try value.encode(n) }
        }
    }
    nonisolated static var home: URL { RekordboxHome.now.folder }
    private(set) static weak var shared: LibraryRefresh?
    private weak var lib: Library?
    private var due = false
    private var followed = Date.distantPast
    private lazy var files = lib.map { LiveFiles($0, library: library) { [weak self] in self?.stir() } }
    private let given: URL?, catalog, program: URL
    private var library: URL { given ?? Self.home }
    private let words: [String]
    private var timer: Timer?
    private var active: NSObjectProtocol?
    private(set) var running = false
    private(set) var runs = 0
    private var told = false
    private var ready: LibraryUpdate?
    var welcome = false

    init(_ lib: Library, library: URL? = nil,
         program: URL = LibraryBridge.snapshot.tool, words: [String] = LibraryBridge.snapshot.words) {
        self.lib = lib
        given = library
        self.program = program
        self.words = words
        catalog = lib.data.appendingPathComponent("catalog.json")
        Self.shared = self
    }

    func start() {
        active = NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.check() }
        }
        let timer = Timer(timeInterval: 300, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { if NSApp.isActive { self?.check() } }
        }
        timer.tolerance = 60
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        DispatchQueue.main.asyncAfter(deadline: .now() + (lib.map(FirstWindow.shows) == true ? 0 : 3)) { [weak self] in
            self?.files?.follow()
            self?.check()
        }
    }

    /// Rekordbox saved something. Follow it soon while the window is in view. Coming back to the app checks anyway.
    private func stir() {
        guard !due else { return }
        due = true
        DispatchQueue.main.asyncAfter(deadline: .now() + max(2, 20 - Date().timeIntervalSince(followed))) { [weak self] in
            guard let self else { return }
            self.due = false
            guard NSApp.windows.contains(where: { $0.isVisible && $0.occlusionState.contains(.visible) }) else { return }
            self.followed = Date()
            if self.running || self.ready != nil || self.lib?.units.contains(where: \.playing) == true { self.stir() } else { self.check(quietly: true) }
        }
    }

    private func now() -> [[Field]] {
        Self.names.compactMap { name in
            var s = stat()
            guard stat(library.appendingPathComponent(name).path, &s) == 0 else { return nil }
            return [.name(name), .number(Int(s.st_ino)), .number(Int(s.st_size)), .number(s.st_mtimespec.tv_sec * 1_000_000_000 + s.st_mtimespec.tv_nsec)]
        }
    }
    var outdated: Bool {
        let files = now(), saved = try? Data(contentsOf: catalog.deletingPathExtension().appendingPathExtension("source.json"))
        if !files.isEmpty, ["sets.json", "smart.json", "history.json", "tags.json", "device.json"].contains(where: { access(catalog.deletingLastPathComponent().appendingPathComponent($0).path, F_OK) != 0 }) { return true }
        let source = saved.flatMap { try? JSONDecoder().decode(Source.self, from: $0) }
        return !files.isEmpty && (source?.version != 6 || source?.files != files)
    }

    var swapped: Bool {
        let saved = (try? Data(contentsOf: catalog.deletingPathExtension().appendingPathExtension("source.json"))).flatMap { try? JSONDecoder().decode(Source.self, from: $0) }
        func mark(_ files: [[Field]]?) -> Field? { files?.first { $0.first == .name("master.db") }?.dropFirst().first }
        guard let was = mark(saved?.files), let own = mark(now()) else { return false }
        return was != own
    }

    private var missing: String {
        guard library == Self.home, let place = TakeOver.find(), place.state != .ready, place.state != .none else { return "The Rekordbox library is not there. NU CRATE shows it as it was." }
        return [place.title, place.help].compactMap { $0 }.joined(separator: " ")
    }

    func check(asked: Bool = false, quietly: Bool = false) {
        guard let lib, !running, ready == nil else { return }
        if given == nil { FirstNews.shared.look() }
        guard outdated else {
            FirstNews.shared.tell(now().isEmpty ? .idle : .ready)
            if asked { lib.hint(now().isEmpty ? missing : "The library is up to date.") }
            return join()
        }
        if lib.units.contains(where: \.playing) { if asked { lib.hint("Pause the decks to refresh the library.") }; return }
        guard FileManager.default.isExecutableFile(atPath: program.path) else {
            if asked || !told { told = true; lib.hint("The library cannot refresh. " + Edition.missing) }
            FirstNews.shared.tell(.failed(Edition.missing))
            return
        }
        running = true
        runs += 1
        FirstNews.shared.tell(.reading)
        let task = Process(), next = catalog.deletingLastPathComponent().appendingPathComponent("catalog.next.json")
        task.executableURL = program
        task.arguments = words + ["--library", library.path, "--out", next.path]
        task.qualityOfService = asked || FirstWindow.shows(lib) ? .userInitiated : .background
        let said: Pipe? = Pipe.sealed, bare = lib.tracks.count == 0, patience = 900.0
        task.standardOutput = said ?? FileHandle.nullDevice as Any
        task.standardError = FileHandle.nullDevice
        let live = catalog
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let result = Result { try Self.take(task, next, live, bare, said) }
            DispatchQueue.main.async { self?.finish(result, asked, quietly) }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + patience) { if task.isRunning { task.terminate() } }
    }

    nonisolated private static func take(_ task: Process, _ next: URL, _ live: URL, _ bare: Bool, _ said: Pipe?) throws -> LibrarySource? {
        try task.run()
        let reason = said.flatMap(SnapshotLine.follow)
        task.waitUntilExit()
        if task.terminationStatus == 75 { return nil }
        guard task.terminationStatus == 0 else { throw LibraryTrouble(reason: reason ?? "") }
        let source = try Library.readCatalog(next)
        guard bare || !source.tracks.isEmpty else { throw CocoaError(.fileReadCorruptFile) }
        for kind in ["json", "source.json"] {
            let from = next.deletingPathExtension().appendingPathExtension(kind), to = live.deletingPathExtension().appendingPathExtension(kind)
            guard rename(from.path, to.path) == 0 else { throw CocoaError(.fileWriteUnknown) }
        }
        return source
    }

    private func finish(_ result: Result<LibrarySource?, Error>, _ asked: Bool, _ quietly: Bool) {
        switch result {
        case .success(let source?):
            EarlierSets.shared.reload()
            lib?.stick.look()
            prepare(source)
        case .success(nil): (running, _) = (false, FirstNews.shared.tell(.failed("The library is busy. Try again in a moment.")))
        case .failure(let error):
            running = false
            FirstNews.shared.tell(.failed((error as? LibraryTrouble)?.reason ?? ""))
            let reason = (error as? LibraryTrouble)?.reason ?? ""
            if asked || !told && !quietly, lib.map(FirstWindow.shows) != true { told = true; lib?.hint("The library did not refresh. " + (reason.isEmpty ? "The previous one stays in use." : reason)) }
        }
    }

    func join() {
        guard let lib, !running, ready == nil, !lib.added.isEmpty, !lib.units.contains(where: \.playing) else { return }
        running = true
        let added = lib.added, plain = lib.plain, hidden = lib.removals.hidden.songs
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let found = added.pair(plain, hidden)
            DispatchQueue.main.async {
                self?.running = false
                if found { self?.prepare(plain) }
            }
        }
    }

    private func joined(_ update: LibraryUpdate) -> String? {
        let both = update.moves.filter { move in !move.own && update.plain.places[move.to].map { update.plain.tracks[$0].path.lowercased() != move.song.path.lowercased() } == true }
        guard let first = both.first else { return nil }
        return both.count == 1 ? "“\(first.song.title)” was in here twice. It is one track now." : "\(both.count.formatted()) tracks were in here twice. Each is one track now."
    }

    func prepare(_ source: LibrarySource) {
        guard let lib else { return }
        running = true
        let history = lib.history, tracks = lib.tracks, smart = lib.smart, removals = lib.removals, mytags = lib.mytags.store, added = lib.added
        DispatchQueue.global(qos: .utility).async { [weak self] in
            _ = added.pair(source, removals.hidden.songs)
            var update = try? LibraryUpdate(source, added, removals, history, fresh: true)
            update?.compare(tracks)
            if let next = update {
                let rules = smart.renewed()
                rules.host(added.rows)
                _ = rules.follow(Set(history.map(\.original.id)), next.tracks, next.original)
                update?.smart = rules
                update?.mytags = mytags.renewed()
            }
            let found = update
            DispatchQueue.main.async {
                guard let self else { return }
                self.running = false
                self.ready = found
                if found == nil {
                    FirstNews.shared.tell(.failed(""))
                    if !self.told { self.told = true; self.lib?.hint("The library did not refresh. The previous one stays in use.") }
                }
                self.place()
            }
        }
    }

    private func place() {
        guard let lib, let update = ready else { return }
        guard lib.settled else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.place() }
            return
        }
        ready = nil
        let waiting = welcome && lib.selected == nil && lib.tracks.isEmpty
        if !update.moves.isEmpty, lib.move(update.moves, update.plain) {
            if let said = joined(update) { lib.hint(said) }
            prepare(update.plain)
        } else if lib.adopt(update) {
            FirstNews.shared.tell(.ready)
            welcome = false
            if waiting { IntroGate.afterRead(lib) }
            files?.follow()
        } else { prepare(update.plain) }
    }
}

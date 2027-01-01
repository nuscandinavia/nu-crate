import AVFoundation
import AppKit
import SwiftUI
import StudioKit

@main struct FaultCheck {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        signal(SIGXFSZ, SIG_IGN)
        try files()
        try copies()
        try start()
        try suggestions()
        try twoDecks()
        try unset()
        try browsing()
        try recordings()
        try transport()
        print(failed == 0 ? "ALL PASS" : "\(failed) FAILED")
        exit(failed == 0 ? 0 : 1)
    }
    @MainActor static var failed = 0
    @MainActor static func check(_ name: String, _ ok: Bool, _ detail: @autoclosure () -> String = "") {
        if !ok { failed += 1 }
        print(ok ? "PASS" : "FAIL", name, ok ? "" : detail())
    }
    @MainActor static func with(_ count: Int, _ body: (Fixture) throws -> Void) throws {
        let f = try Fixture(count)
        defer { try? FileManager.default.removeItem(at: f.folder) }
        try autoreleasepool { try body(f) }
    }
    static func argument(_ key: String, _ value: Any?) {
        var all = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
        all[key] = value
        UserDefaults.standard.setVolatileDomain(all, forName: UserDefaults.argumentDomain)
    }
    @MainActor static func damaged(_ f: Fixture, _ name: String) -> [Data] {
        let all = (try? FileManager.default.contentsOfDirectory(atPath: f.folder.path)) ?? []
        return all.filter { $0.hasPrefix(name + ".damaged-") }.compactMap { f.file($0) }
    }

    @MainActor static func files() throws {
        try with(40) { f in
            var lib = try f.library()
            for n in 1...3 { lib.patchInfo(id: "100\(n)") { $0.rating = n } }
            lib.persist([Shelf(id: "nu-1", name: "Mine", parent: "root", order: 0, kind: 0, ids: ["1001"], unavailable: false),
                         Shelf(id: "nu-2", name: "Two", parent: "root", order: 1, kind: 0, ids: ["1002"], unavailable: false)])
            let whole = f.file("changes.json")!, lists = f.file("playlists.json")!
            let cut = whole.prefix(whole.count - 200), torn = lists.prefix(lists.count - 20)
            try cut.write(to: f.folder.appendingPathComponent("changes.json"))
            try torn.write(to: f.folder.appendingPathComponent("playlists.json"))
            lib = try f.library()
            check("a cut journal gives its whole entries", lib.history.count == 2 && lib.tracks["1002"]!.rating == 2, "\(lib.history.count)")
            check("cut playlists give their whole entries", lib.custom.map(\.name) == ["Mine"], "\(lib.custom.map(\.name))")
            check("the damaged files are kept", damaged(f, "changes") == [cut] && damaged(f, "playlists") == [torn])
            check("and named", lib.message.contains("was damaged"), lib.message)
            lib.patchInfo(id: "1004") { $0.rating = 5 }
            lib = try f.library()
            check("editing goes on after a repair", lib.history.count == 3 && lib.tracks["1004"]!.rating == 5 && lib.message.isEmpty, "\(lib.history.count) \(lib.message)")
            for (name, bytes) in [("empty", Data()), ("a wrong root", Data("{\"a\":1}".utf8)), ("noise", Data([0, 255, 91, 123, 34]))] {
                try bytes.write(to: f.folder.appendingPathComponent("changes.json"))
                lib = try f.library()
                lib.patchInfo(id: "1005") { $0.rating = 3 }
                lib = try f.library()
                check("a journal with \(name) still opens and saves", lib.history.count == 1 && lib.tracks["1005"]!.rating == 3, "\(lib.history.count) \(lib.message)")
            }
        }
        try with(40) { f in
            let lib = try f.library()
            lib.patchInfo(id: "1001") { $0.rating = 1 }
            lib.load("1002", to: 1)
            let good = f.file("changes.json")!, names = try FileManager.default.contentsOfDirectory(atPath: f.folder.path).count
            var old = rlimit(); getrlimit(RLIMIT_FSIZE, &old)
            var low = rlimit(rlim_cur: 900, rlim_max: old.rlim_max); setrlimit(RLIMIT_FSIZE, &low)
            lib.patchInfo(id: "1003") { $0.rating = 2 }
            let text = lib.message
            lib.message = ""
            lib.units[0].seek(64); lib.units[0].addMemory()
            let deck = lib.message
            let kept = lib.persist([Shelf(id: "nu-1", name: String(repeating: "x", count: 2000), parent: "root", order: 0, kind: 0, ids: [], unavailable: false)])
            setrlimit(RLIMIT_FSIZE, &old)
            check("a full disk keeps the old journal", f.file("changes.json") == good && lib.history.count == 1 && lib.tracks["1003"]!.rating == 0)
            check("a full disk is named", text.contains("Could not save") && deck.contains("Could not save") && !kept && lib.custom.isEmpty, "\(text) | \(deck)")
            check("no half files stay", try FileManager.default.contentsOfDirectory(atPath: f.folder.path).count <= names + 1)
            lib.units[0].seek(96); lib.units[0].addMemory()
            check("the next deck edit saves both", lib.tracks["1002"]!.memory == [0, 32, 64, 96] && lib.history.count == 2, "\(lib.tracks["1002"]!.memory)")
        }
    }

    @MainActor static func copies() throws {
        try with(40) { f in
            let a = try f.library(), b = try f.library()
            a.patchInfo(id: "1001") { $0.rating = 1 }
            b.patchInfo(id: "1002") { $0.rating = 2 }
            a.patchInfo(id: "1003") { $0.rating = 3 }
            func list(_ id: String, _ name: String) -> Shelf { Shelf(id: id, name: name, parent: "root", order: 0, kind: 0, ids: [], unavailable: false) }
            a.persist([list("nu-a", "A")])
            b.persist([list("nu-b", "B")])
            a.persist(a.custom + [list("nu-c", "C")])
            let c = try f.library()
            check("two copies keep each other's edits", c.history.count == 3 && c.tracks["1001"]!.rating == 1 && c.tracks["1002"]!.rating == 2 && c.tracks["1003"]!.rating == 3, "\(c.history.count)")
            check("two copies keep each other's playlists", Set(c.custom.map(\.name)) == ["A", "B", "C"], "\(c.custom.map(\.name))")
            a.persist(a.custom.filter { $0.id != "nu-a" })
            check("a deleted playlist stays deleted", try Set(f.library().custom.map(\.name)) == ["B", "C"])
        }
    }

    @MainActor static func start() throws {
        try with(40) { f in
            f.lists += [("20", "oct 26", 1), ("21", "nov 26", 1), ("22", "dec 26", 1), ("23", "jan 27", 1), ("24", "feb 27", 0)].map { f.shelf($0.0, $0.1, $0.2 == 1 ? ["1001"] : []) }
            try f.write()
            let lib = try f.library()
            func day(_ text: String) -> Date { ISO8601DateFormatter().date(from: text + "T12:00:00Z")! }
            @MainActor func at(_ last: String?, _ date: String) -> String { lib.startFolder(last, day(date)) }
            let fallback = "all"
            check("month names stay ordinary playlists", lib.lists.first { $0.id == "22" }?.kind == 0)
            check("the first start opens All tracks", at(nil, "2026-12-23") == "all" && at(nil, "2027-01-02") == "all")
            check("an empty month has no effect", at(nil, "2027-02-03") == "all")
            check("the selected month stays selected", at("21", "2026-12-23") == "21")
            check("an ordinary list, All tracks and a later month stay", at("10", "2026-12-23") == "10" && at("all", "2026-12-23") == "all" && at("23", "2026-12-23") == "23")
            check("a deleted list gives the default selection", at("99", "2026-12-23") == fallback)
            check("no month lists give All tracks", { f.lists = []; try? f.write(); return try? f.library().startFolder(nil, Date()) }() == "all")
            try FileManager.default.copyItem(at: f.folder.appendingPathComponent("one.wav"), to: f.folder.appendingPathComponent("gone.wav"))
            f.change("1004", ["path": f.folder.appendingPathComponent("gone.wav").path])
            try f.write()
            try FileManager.default.removeItem(at: f.folder.appendingPathComponent("gone.wav"))
            let before = UserDefaults.standard.stringArray(forKey: "studio.loaded")
            argument("studio.loaded", ["1003", "1004", "9999", "1005"])
            let next = try f.library()
            check("the last decks return, a missing file does not", next.units.map(\.id) == ["1003", "", "", ""] && next.active == 1, "\(next.units.map(\.id))")
            next.setCount(4)
            check("four decks bring the rest back", next.units.map(\.id) == ["1003", "", "", "1005"] && next.active == 1, "\(next.units.map(\.id))")
            argument("studio.loaded", before)
        }
    }

    @MainActor static func suggestions() throws {
        try with(40) { f in
            f.tracks[3]["protected"] = true
            f.tracks[4]["hot"] = ["A": 0, "C": 32, "G": 50]
            f.tracks[4]["pinkHot"] = ["G"]
            try f.write()
            let lib = try f.library()
            func plan(_ hot: [String: Double], _ memory: [Double] = [0, 32], _ pink: [String] = [], bpm: Double = 120) -> CuePlan {
                CuePlan(bpm: bpm, first: 0, hot: hot, memory: memory, pinkHot: pink, pinkMemory: [])
            }
            lib.load("1001", to: 1); lib.load("1002", to: 2)
            lib.units[1].toggleHotColor("C")
            check("a manual color is kept", lib.tracks["1002"]!.manualColors == ["C": true], "\(String(describing: lib.tracks["1002"]!.manualColors))")
            lib.units[0].playPause()
            let count = lib.history.count
            let refused = lib.applyCues([("1001", plan(["C": 40])), ("1002", plan(["C": 32, "D": 48])), ("1003", plan(["C": 40])), ("1004", plan(["C": 40, "G": 60], [0, 40])),
                                         ("1005", plan(["C": 40], bpm: 5)), ("1006", plan(["C": 500])), ("1007", plan(["C": 40], Array(stride(from: 0, to: 110, by: 10)))),
                                         ("404", plan([:])), ("1008", plan(["C": 40])), ("1008", plan(["C": 64])), ("1009", plan(["C": 32]))], action: "Suggested cues")
            check("cues: playing, protected, broken and unknown are refused", refused == ["1001", "1003", "1005", "1006", "1007", "404"], "\(refused)")
            check("cues: one entry per changed track", lib.history.count == count + 3 && Set(lib.history.suffix(3).map(\.action)) == ["Suggested cues"], "\(lib.history.count - count)")
            check("cues: the free G stays, with its memory cue's color", lib.tracks["1004"]!.hot == ["C": 40, "G": 50] && lib.tracks["1004"]!.pinkHot.isEmpty, "\(lib.tracks["1004"]!.hot)")
            check("cues: an unmoved manual color stays", lib.tracks["1002"]!.pinkHot == ["C"] && lib.tracks["1002"]!.manualColors == ["C": true])
            check("cues: a loaded deck follows", lib.units[1].hot == ["C": 32, "D": 48] && !lib.units[1].canUndo)
            check("cues: the first of two proposals counts", lib.tracks["1008"]!.hot == ["C": 40])
            lib.units[1].seek(80); lib.units[1].addMemory()
            check("cues: the deck edits on", lib.tracks["1002"]!.memory == [0, 32, 80], lib.message)
            lib.undoBrowserEdit()
            check("cues: one undo takes all back, not a later edit", lib.tracks["1008"]!.hot == ["C": 32] && lib.tracks["1004"]!.hot == ["A": 0, "C": 32, "G": 50] && lib.tracks["1002"]!.memory == [0, 32, 80])
            lib.units[0].pause()
        }
    }

    @MainActor static func twoDecks() throws {
        try with(40) { f in
            let lib = try f.library(), one = lib.units[0], two = lib.units[1]
            for d in lib.visible { d.connect(lib.visible) }
            lib.load("1001", to: 1); lib.load("1001", to: 2)
            one.seek(64); one.addMemory()
            check("the other deck shows the edit", two.memory == [0, 32, 64], "\(two.memory)")
            two.seek(96); two.addMemory()
            check("both decks' edits are saved", lib.tracks["1001"]!.memory == [0, 32, 64, 96] && one.memory == two.memory && lib.history.count == 2, "\(lib.tracks["1001"]!.memory) \(lib.message)")
            one.undo()
            check("an old undo cannot remove the other deck's edit", lib.tracks["1001"]!.memory == [0, 32, 64, 96] && !one.canUndo)
            two.undo()
            check("undo reaches both decks", lib.tracks["1001"]!.memory == [0, 32, 64] && one.memory == [0, 32, 64])
            two.playPause()
            one.seek(80); one.addMemory()
            check("a playing deck takes the cue and plays on", two.playing && two.memory == [0, 32, 64, 80])
            two.pause()
            lib.load("1002", to: 1); lib.load("1001", to: 1)
            one.undo()
            check("no undo after a reload", one.memory == [0, 32, 64, 80] && !one.canUndo)
        }
    }

    @MainActor static func unset() throws {
        try with(40) { f in
            for (n, hot) in [(1, [:]), (2, ["A": 3.1])] as [(Int, [String: Double])] {
                f.tracks[n].merge(["bpm": 0, "hot": hot, "memory": [Double]()]) { $1 }
            }
            try f.write()
            let lib = try f.library(), deck = lib.units[0]
            lib.load("1001", to: 1)
            deck.seek(10.23); deck.addMemory()
            check("no tempo: a memory stays where it is put", deck.memory == [10.23], "\(deck.memory)")
            check("no tempo: none is made up", lib.tracks["1001"]!.bpm == 0 && lib.tracks["1001"]!.memory == [10.23], "\(lib.tracks["1001"]!.bpm)")
            let count = lib.history.count
            deck.setHot("C")
            check("no tempo: a hot cue stays where it is put", deck.hot == ["C": 10.23] && deck.memory == [10.23] && lib.history.count == count + 1, "\(deck.hot) \(deck.error ?? "")")
            check("no tempo: 120 can be set", DeckTempo.grid.commit("120", to: deck) && lib.tracks["1001"]!.bpm == 120, "\(lib.tracks["1001"]!.bpm) \(deck.error ?? "")")
            deck.undo()
            check("no tempo: undo takes it back", lib.tracks["1001"]!.bpm == 0 && !deck.gridded)
            lib.patchInfo(id: "1002") { $0.bpm = 128 }
            check("no tempo: the browser sets it", lib.tracks["1002"]!.bpm == 128 && lib.tracks["1002"]!.hot == ["A": 3.1], lib.message)
            lib.patchInfo(id: "1001") { $0.bpm = 130 }
            check("no tempo: the deck takes the browser's", deck.bpm == 130 && deck.gridded && deck.memory == [10.23], "\(deck.bpm)")
        }
    }

    @MainActor static func browsing() throws {
        try with(400) { f in
            let odd = ["100% (Übermut) [VIP]", "a\"b\\c", "AC/DC & Søn", "ひかり", "🎧 mix", "naïve*?", "tab\tname"]
            for (i, name) in odd.enumerated() { f.tracks[i]["title"] = name }
            f.tracks[9]["genre"] = "DNB"
            f.lists.append(f.shelf("30", "holes", ["1000", "404", "1001", "404", "1002"]))
            try f.write()
            let lib = try f.library()
            lib.choose("all")
            @MainActor func find(_ text: String) -> [String] { lib.query = text; lib.applyQuery(); return lib.rows }
            for (text, i) in [("100%", 0), ("ubermut", 0), ("ÜBER", 0), ("(über [vip", 0), ("\"b\\", 1), ("søn &", 2), ("ひか", 3), ("🎧", 4), ("naive*?", 5), ("tab name", 6)] {
                check("filter \(text)", find(text) == ["\(1000 + i)"], "\(lib.rows.prefix(4))")
            }
            check("filter of spaces shows all", find("  \t ").count == 400)
            check("filter without a match", find("%s\0x").isEmpty && lib.selectedIndex == nil)
            check("filter back", find("").count == 400 && lib.selectedIndex != nil)
            lib.choose("30")
            for sort in BrowserColumn.allCases.compactMap(\.sort) + ["Order"] {
                for reversed in [false, true] {
                    lib.sort = sort; lib.reversed = reversed; lib.rebuild()
                    if lib.entries.count != 5 || Set(lib.entries.map(\.position)).count != 5 { check("sort \(sort) keeps every row", false, "\(lib.rows)") }
                }
            }
            check("every sort keeps rows without a track", lib.rows.count == 5)
            lib.choose("all")
            lib.arrange("Artist")
            lib.selected = "1009"
            let place = lib.selectedIndex!
            lib.patchInfo(id: "1009") { $0.artist = "Zz last" }
            check("the selection follows an edited row", lib.selected == "1009" && lib.selectedIndex != place && lib.rows.last == "1009", "\(lib.rows.suffix(2))")
            lib.selectTracks(["1010", "1011", "1012"])
            lib.patchInfo(ids: lib.selectedTracks) { $0.artist = "Aa first" }
            check("several rows stay selected", Set(lib.selectedTracks) == ["1010", "1011", "1012"] && Array(lib.rows.prefix(3)).sorted() == ["1010", "1011", "1012"])
            lib.query = "aa first"; lib.applyQuery()
            lib.selected = "1011"
            lib.patchInfo(id: "1011") { $0.artist = "Gone" }
            check("an edit that leaves the filter moves the selection on", lib.rows == ["1010", "1012"] && lib.selected != nil && lib.selected != "1011", "\(lib.rows) \(lib.selected ?? "nil")")
        }
    }

    @MainActor static func recordings() throws {
        try with(40) { f in
            func make(_ name: String, _ rate: Double, _ channels: UInt32, _ seconds: Double) throws -> String {
                let url = f.folder.appendingPathComponent(name)
                let layout = AVAudioChannelLayout(layoutTag: channels == 1 ? kAudioChannelLayoutTag_Mono : channels == 2 ? kAudioChannelLayoutTag_Stereo : kAudioChannelLayoutTag_MPEG_5_1_A)!
                let format = AVAudioFormat(standardFormatWithSampleRate: rate, channelLayout: layout)
                let file = try AVAudioFile(forWriting: url, settings: format.settings)
                let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(rate * seconds))!
                block.frameLength = block.frameCapacity
                for i in 0..<Int(block.frameLength) { for c in 0..<Int(channels) { block.floatChannelData![c][i] = 0.3 * sin(Float(i) * 0.05) } }
                try file.write(from: block)
                return url.path
            }
            try Data("no audio".utf8).write(to: f.folder.appendingPathComponent("text.aiff"))
            let cases: [(Int, String, Double)] = [(1, try make("mono.wav", 44_100, 1, 4), 4), (2, try make("high.wav", 96_000, 2, 4), 4), (3, try make("short.wav", 44_100, 2, 0.05), 0.05),
                                                  (4, try make("six.wav", 48_000, 6, 2), 0), (5, f.folder.appendingPathComponent("text.aiff").path, 0), (6, f.folder.appendingPathComponent("none.aiff").path, 0)]
            for (n, path, _) in cases { f.tracks[n].merge(["path": path, "duration": 4, "hot": [String: Double](), "memory": [0, 3]]) { $1 } }
            try f.write()
            let lib = try f.library(), deck = lib.units[0]
            for (n, path, length) in cases {
                let name = URL(fileURLWithPath: path).lastPathComponent
                lib.load("100\(n)", to: 1)
                guard length > 0 else {
                    let message = deck.error
                    deck.playPause()
                    check("\(name) is refused aloud", message == (["six.wav": "This file cannot be played", "text.aiff": "This file cannot be played"][name] ?? "The track file was not found") && !deck.playing && deck.error != nil, deck.error ?? "no message")
                    continue
                }
                f.wait { deck.waveReady }
                check("\(name) loads", deck.error == nil && deck.waveReady && abs(deck.duration - length) < 0.001, "\(deck.error ?? "") \(deck.duration)")
                deck.playPause()
                let started = deck.playing
                f.wait(0.3) { false }
                check("\(name) plays", started && deck.error == nil && (length < 0.3 ? !deck.playing && deck.position == 0 : deck.playing && deck.position > 0.1), "\(deck.playing) \(deck.position) \(deck.error ?? "")")
                deck.jump(4); deck.jump(-64); deck.seek(length); deck.loop(4); deck.memoryJump(1); deck.memoryJump(-1)
                check("\(name) stays inside", deck.position >= 0 && deck.position < length && (deck.loopRange?.upperBound ?? 0) <= length, "\(deck.position)")
                deck.pause()
            }
            let usual = Deck.clouded, coming = "Downloading this track from the cloud"
            Deck.clouded = { $0.hasSuffix("high.wav") || $0.hasSuffix("none.aiff") }
            lib.load("1002", to: 1)
            check("a song in the cloud says so and holds nothing up", deck.error == coming && !deck.waveReady && deck.id == "1002", deck.error ?? "")
            f.wait { deck.waveReady }
            check("it opens by itself when it is there", deck.error == nil && deck.waveReady && abs(deck.duration - 4) < 0.001, deck.error ?? "")
            deck.playPause(); f.wait(0.2) { false }
            check("and plays", deck.playing && deck.position > 0.05)
            deck.pause()
            lib.load("1006", to: 1)
            f.wait { deck.error != coming }
            check("one that never comes is refused aloud", deck.error == "This track could not be downloaded", deck.error ?? "")
            lib.load("1002", to: 1); lib.load("1001", to: 1)
            f.wait { deck.waveReady }
            f.wait(0.3) { false }
            check("a later load wins over one from the cloud", deck.id == "1001" && deck.error == nil && deck.path.hasSuffix("mono.wav"))
            Deck.clouded = usual
            for _ in 0..<20 { lib.load("1001", to: 1); lib.load("1002", to: 1); lib.load("1007", to: 1) }
            check("a load while a load runs waits for the last", !deck.waveReady || deck.bands.levels.count > 0)
            f.wait(10) { deck.waveReady }
            let shown = deck.bands.data
            let wanted = try WaveBands.build(URL(fileURLWithPath: deck.path)).data
            check("the last load wins", deck.id == "1007" && shown == wanted && deck.error == nil)
            let path = deck.path
            deck.playPause()
            try FileManager.default.removeItem(atPath: path)
            f.wait(0.4) { false }
            check("a deleted file plays on from memory", deck.playing && deck.position > 0.1)
            deck.pause()
            lib.load("1007", to: 1)
            check("a deleted file is refused on the next load", deck.error == "The track file was not found")
            for (path, reason) in [("tidal:tracks:1", "Streaming tracks cannot be played here"), ("/v4/catalog/tracks/1", "Streaming tracks cannot be played here"), ("/Volumes/No Such Drive/a.aiff", "“No Such Drive” is not connected")] {
                deck.load(id: "x", title: "x", artist: "", key: "", genre: "", path: path, duration: 4, bpm: 0, first: 0, hot: [:], memory: [])
                check("\(path) says why", deck.error == reason, deck.error ?? "")
            }
        }
    }

    @MainActor static func transport() throws {
        try with(40) { f in
            let lib = try f.library()
            lib.setCount(4)
            let decks = lib.units
            for d in decks { d.connect(lib.visible) }
            for n in 1...4 { lib.load("100\(n)", to: n) }
            let deck = decks[0], end = deck.duration
            deck.seek(end - 1); deck.loop(4)
            check("a loop past the end is refused aloud", deck.loopRange == nil && deck.error == "Loop exceeds track", "\(String(describing: deck.loopRange))")
            deck.loop(1)
            check("a loop that fits is set", deck.loopRange.map { $0.upperBound <= end } == true)
            deck.resizeLoop(16)
            check("a loop does not grow past the end", deck.loopRange.map { $0.upperBound <= end } == true && deck.error != nil)
            deck.toggleLoop()
            deck.seek(0.1); deck.addMemory()
            check("quantize at the start", deck.memory == [0, 32], "\(deck.memory)")
            deck.seek(end); deck.addMemory()
            check("quantize at the end", deck.memory.allSatisfy { $0 >= 0 && $0 < end }, "\(deck.memory)")
            deck.seek(0); deck.jump(-16)
            check("a jump stops at the start", deck.position == 0)

            check("four decks load", decks.allSatisfy { $0.error == nil || $0 === deck }, "\(decks.map(\.error))")
            decks[0].setMaster()
            decks[1].sync(to: decks[0])
            decks[0].playPause(); decks[1].playPause()
            f.wait(1) { decks[1].syncState == .locked }
            check("two decks lock", decks[1].syncState == .locked, "\(decks[1].syncState)")
            decks[0].pause()
            check("a master that stops leaves the other playing, armed", decks[1].playing && decks[1].syncState == .armed, "\(decks[1].syncState)")
            decks[0].playPause()
            check("the other deck leads now", decks[1].isMaster && !decks[0].isMaster)
            f.wait(1) { decks[0].syncState == .locked }
            check("and it locks again", decks[0].syncState == .locked, "\(decks[0].syncState)")

            decks[3].setMaster(); decks[3].playPause()
            f.wait(0.2) { false }
            lib.active = 4
            lib.setCount(2)
            for d in lib.visible { d.connect(lib.visible) }
            check("four to two decks stops deck 4 only", !decks[3].playing && decks[0].playing && decks[1].playing && lib.active == 2)
            check("one of the two is master", lib.visible.filter(\.isMaster).count == 1 && decks[1].isMaster != decks[0].isMaster)
            NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification, object: nil)
            let at = decks[0].position
            f.wait(0.2) { false }
            check("the playhead runs on after a display change", decks[0].position > at)
            for rate in [48_000.0, 96_000, 44_100] {
                StudioRack.shared.change(rate: rate)
                let at = decks[0].position
                f.wait(0.3) { false }
                check("an output at \(Int(rate)) Hz plays on", decks[0].playing && decks[0].position > at + 0.1 && decks[0].error == nil, "\(decks[0].position - at)")
            }
            for d in decks { d.pause() }
        }
    }
}

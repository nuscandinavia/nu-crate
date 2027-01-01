import AppKit
import SwiftUI
import StudioKit

@main struct Matching {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        saved.set(true, forKey: "studio.match.open")
        saved.set("same", forKey: "studio.match.keys"); saved.set(2, forKey: "studio.match.range")
        saved.set(false, forKey: "studio.match.collection"); saved.set(false, forKey: "studio.match.sets")
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!
        let lib = try Library()
        lib.choose("all")
        func pool() -> MatchPool { MatchPool(lib.allIDs, lib.tracks, sets: EarlierSets.shared.sets, file: SoundProfiles.shared.file, tags: lib.tagText)! }
        let wait = Date().addingTimeInterval(3)
        while EarlierSets.shared.sets.isEmpty, Date() < wait { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        if let list = CommandLine.arguments.first(where: { $0.hasPrefix("judge=") }) { judge(lib, pool(), Int(list.dropFirst(6)) ?? 10); exit(0) }

        let before = footprint()
        var building = Stat(), ranking = Stat()
        let whole = pool()
        let kept = (0..<5).map { _ in pool() }, held = (footprint() - before) / Double(kept.count + 1)
        for _ in 0..<8 { time(&building) { _ = pool() } }
        let deck = lib.units[0]
        for _ in 0..<100 { time(&ranking) { _ = whole.rank(id: deck.id, bpm: deck.bpm, key: deck.key) } }
        report("read \(whole.ids.count) songs, \(whole.covered) measured", building)
        report("rank all of them", ranking)
        print(String(format: "%-46@ %.1f MB", "memory of the pool" as NSString, held))

        let stand = Stand(SidePanel(lib: lib), NSSize(width: 340, height: 860))
        let ready = Date().addingTimeInterval(12)
        while !lib.visible.allSatisfy({ $0.waveReady || $0.error != nil }) && Date() < ready { stand.pump(0.1) }
        lib.visible.forEach { $0.connect(lib.visible); $0.autoSync = false }
        deck.setMaster()
        stand.pump(1.2)
        typealias Found = (rows: [TrackMatch], known: Int)
        func found() -> Found { whole.rank(id: deck.id, bpm: (deck.bpm * deck.rate * 100).rounded() / 100, key: CueKernel.camelot(deck.key, shift: deck.semitones) ?? "", heard: lib.playedSet) }
        func found(_ id: String, _ rate: Double = 1) -> Found { whole.rank(id: id, bpm: (lib.tracks[id]!.bpm * rate * 100).rounded() / 100, key: CueKernel.camelot(lib.tracks[id]!.key) ?? "", heard: lib.playedSet) }
        func ids(_ found: Found) -> [String] { found.rows.map { whole.ids[Int($0.index)] } }
        func order() -> [String] { ids(found()) }
        func name(_ id: String) -> String { lib.tracks[id]!.title + ", " + lib.tracks[id]!.artist }
        func shows(_ id: String) -> Bool { stand.find(name(id)) != nil }
        var page: NSScrollView { stand.rig.scrollers().last! }
        var top: CGFloat { page.contentView.bounds.minY }
        func rows() -> Int { order().prefix(400).filter(shows).count }
        func middle(_ label: String) -> CGFloat? {
            guard let hit = stand.find(label) else { return nil }
            typealias Frame = @convention(c) (NSObject, Selector) -> NSRect
            let box = NSSelectorFromString("accessibilityFrame")
            return unsafeBitCast(hit.method(for: box), to: Frame.self)(hit, box).midY
        }
        func split(_ found: Found) -> Bool {
            let list = ids(found), n = found.known, height = CGFloat(list.count) * 46 + 10 + (n > 0 ? 56 : 0)
            guard abs((page.documentView?.frame.height ?? 0) - height) < 2, list.prefix(n + 3).allSatisfy(shows) else { return false }
            if n == 0 { return stand.find("From your sets") == nil && stand.find("More matches") == nil }
            guard let own = middle("From your sets"), let more = middle("More matches"), let first = middle(name(list[0])),
                  let last = middle(name(list[n - 1])), let next = middle(name(list[n])) else { return false }
            return own > first && last > more && more > next && abs(last - next - 74) < 1 && abs(first - last - CGFloat(n - 1) * 46) < 1
        }

        let first = order()
        stand.expect("the nearest songs are at the top", first.prefix(6).allSatisfy(shows))
        stand.expect("no buttons", ["Search Collection", "Search Playlist", "BPM range", "Key Compatible", "Exact key", "Search collection"].allSatisfy { stand.find($0) == nil })
        stand.expect("every song has a place in the list", split(found()), "\(page.documentView?.frame.height ?? 0) with \(found().known) pairs")
        stand.expect("only the rows in view are built", (15...50).contains(rows()), "\(rows())")
        stand.shot(out, "top")
        stand.scroll(46 * 300); stand.pump(0.3)
        stand.expect("further down the list goes on", first[305...312].allSatisfy(shows) && !shows(first[0]))
        stand.shot(out, "later")
        for (kind, fits) in [("odd", { (s: Song) in s.bpm != (s.bpm * 10).rounded() / 10 }), ("half", { (s: Song) in (60...95).contains(s.bpm) })] as [(String, (Song) -> Bool)] {
            if let n = first.firstIndex(where: { fits(lib.tracks[$0]!) }) { stand.scroll(46 * CGFloat(max(0, n - 3)) + 60); stand.pump(0.4); stand.shot(out, kind) }
        }
        stand.scroll(46 * 300); stand.pump(0.3)

        let place = top
        deck.setTempo(1.03); stand.pump(1.6)
        stand.expect("while you read the order and the place stay", top == place && first[305...312].allSatisfy(shows))
        stand.expect("the numbers follow", stand.find(name(first[306])).flatMap { $0.perform(NSSelectorFromString("accessibilityValue"))?.takeUnretainedValue() as? String }?.contains("Needs") ?? false)
        lib.markPlayed(first[307]); stand.pump(1)
        stand.expect("a played song stays where you see it", shows(first[307]) && top == place)
        stand.scroll(0); stand.pump(1.5)
        let second = order()
        stand.expect("back at the top the new order shows", second.prefix(6).allSatisfy(shows) && second.prefix(40) != first.prefix(40))
        lib.resetPlayed(); deck.setTempo(1); stand.pump(1.5)

        stand.scroll(46 * 100); stand.pump(0.1)
        lib.units[1].setMaster(); stand.pump(0.2)
        stand.expect("a new master waits while you scroll", shows(first[100]) && top == 46 * 100, "\(top) master \(lib.units[1].isMaster) \(lib.units[1].id != deck.id)")
        stand.pump(2)
        let other = lib.units[1], next = whole.rank(id: other.id, bpm: other.bpm, key: other.key).rows.map { whole.ids[Int($0.index)] }
        stand.expect("then starts at the top with its own list", top == 0 && next.prefix(5).allSatisfy(shows), "\(top)")
        stand.shot(out, "other")
        deck.setMaster(); stand.pump(2)

        var turning = Stat()
        for n in 0..<240 {
            let c = cpu()
            page.contentView.scroll(to: NSPoint(x: 0, y: CGFloat(n) * 180)); page.reflectScrolledClipView(page.contentView)
            stand.rig.root.layoutSubtreeIfNeeded(); CATransaction.flush()
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001))
            turning.add(cpu() - c)
        }
        report("scroll four rows", turning)
        stand.scroll(46 * 20_000); stand.pump(0.4)
        stand.expect("the end of the list is there", shows(order().last!))
        stand.scroll(0); stand.pump(1)

        let played = Set(EarlierSets.shared.sets.joined()).sorted().filter { lib.tracks[$0] != nil }
        func here(_ id: String) -> Bool { FileManager.default.fileExists(atPath: lib.tracks[id]!.path) }
        func pair(_ m: TrackMatch) -> Bool { m.sets > 0 && m.fits > 0 }
        let many = played.first { let f = found($0); return f.known == 8 && f.rows.dropFirst(8).contains(where: pair) }
        let few = played.first { let f = found($0); return (2...5).contains(f.known) && f.rows.contains { $0.sets > 0 && $0.fits == 0 } && found($0, 1.06).known < f.known && here($0) }
        let none = whole.ids.first { found($0).known == 0 && !played.contains($0) }
        stand.expect("songs for each case", played.isEmpty || many != nil && few != nil && none != nil)
        for (kind, id) in [("many", many), ("none", none)] {
            guard let id else { continue }
            MatchFocus.shared.track = id; stand.pump(1.6)
            let now = found(id)
            stand.expect("\(kind) pairs: split and order", split(now), "\(now.known) in the section, \(now.rows.dropFirst(now.known).filter(pair).count) more below")
            stand.expect("\(kind) pairs: only songs that fit", now.rows.prefix(now.known).allSatisfy(pair) && Set(ids(now)).count == now.rows.count)
            stand.shot(out, kind)
        }
        MatchFocus.shared.track = nil
        if let few {
            lib.load(few, to: 1); deck.setMaster()
            let until = Date().addingTimeInterval(12)
            while deck.id != few || !(deck.waveReady || deck.error != nil), Date() < until { stand.pump(0.1) }
            deck.setTempo(1); stand.pump(2)
            let now = found()
            stand.expect("few pairs: split and order", now.known > 0 && split(now), "\(now.known) in the section, \(now.rows.filter { $0.sets > 0 && $0.fits == 0 }.count) out of reach")
            stand.shot(out, "few")
            stand.scroll(20)
            deck.setTempo(1.06); stand.pump(1.6)
            stand.expect("the section stays while you read", split(now) && found().known != now.known, "\(now.known) then \(found().known)")
            stand.scroll(0); stand.pump(1.5)
            stand.expect("back at the top it follows", split(found()), "\(found().known)")
            deck.setTempo(1); stand.pump(1.5)
        }

        weak var gone: MatchModel?
        do { let model = MatchModel(lib); model.follow(0); gone = model }
        stand.pump(1)
        stand.expect("nothing is left when the panel closes", gone == nil)
        saved.set(false, forKey: "studio.match.open"); stand.pump(0.5)
        let ranked = MatchModel.rankings
        var still = Stat()
        for n in 0..<40 { let c = cpu(); deck.setTempo(1 + Double(n % 2) / 200); stand.pump(0.05, every: 0.01); still.add(cpu() - c) }
        deck.setTempo(1)
        report("tempo step with the panel closed", still)
        stand.expect("nothing is ranked while the panel is closed", MatchModel.rankings == ranked && ranked > 0, "\(MatchModel.rankings - ranked)")
        saved.set(true, forKey: "studio.match.open"); stand.pump(1.5)
        stand.expect("it comes back when the panel opens", order().prefix(5).allSatisfy(shows))
        saved.removePersistentDomain(forName: domain)
        print(stand.failed == 0 ? "ALL PASS" : "\(stand.failed) FAILED")
        exit(stand.failed == 0 ? 0 : 1)
    }

    @MainActor static func judge(_ lib: Library, _ pool: MatchPool, _ count: Int) {
        var seen = Set<String>(), picks = [String]()
        for id in pool.ids.sorted(by: { $0.hashValue < $1.hashValue }) {
            guard let song = lib.tracks[id], pool.energy(id) != nil else { continue }
            let kind = song.genre + "\(song.color)" + (pool.energy(id)! > 120 ? "+" : "-")
            if seen.insert(kind).inserted { picks.append(id) }
        }
        func line(_ id: String, _ match: TrackMatch?) -> String {
            let song = lib.tracks[id]!, energy = pool.energy(id).map { String(format: "%.1f", Double($0) / 20) } ?? "–"
            return "\(song.genre):\(song.color) \(CueKernel.camelot(song.key) ?? "–") \(song.bpm) e\(energy) \(song.artist) – \(song.title) [\(song.label ?? "")]" + (match.map { "  <\($0.reasons)>\($0.sets > 0 ? " sets \($0.sets)" : "")" } ?? "")
        }
        for id in picks.prefix(count) {
            let song = lib.tracks[id]!
            print("\n###", line(id, nil))
            for match in pool.rank(id: id, bpm: song.bpm, key: song.key).rows.prefix(20) { print("   ", line(pool.ids[Int(match.index)], match)) }
        }
    }
}

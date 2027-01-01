import AppKit
import SwiftUI
import StudioKit

@main struct ManyUsbBench {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let box = try Fixture(24), fm = FileManager.default
        for i in 0..<24 {
            let folder = box.folder.appendingPathComponent("music/\(i)")
            try fm.createDirectory(at: folder, withIntermediateDirectories: true)
            let song = folder.appendingPathComponent("Song \(i).wav")
            try tone(song, seed: UInt32(i + 1))
            box.tracks[i].merge(["path": song.path, "title": "Night song \(i)", "duration": 2, "hot": ["A": 0.5], "memory": [0.5], "rating": i % 6]) { $1 }
        }
        let ids = box.tracks.map { $0["id"] as! String }
        func list(_ id: String, _ name: String, _ parent: String, _ order: Int, _ ids: [String], _ kind: Int = 0) -> [String: Any] {
            ["id": id, "name": name, "parent": parent, "order": order, "kind": kind, "ids": ids, "unavailable": false]
        }
        box.lists = [list("20", "Sets", "root", 1, [], 1), list("21", "Warm up", "20", 1, Array(ids[0..<8])), list("22", "Peak time", "20", 2, Array(ids[6..<16])),
                     list("23", "Closing", "root", 2, Array(ids[14..<20])), list("24", "New finds", "root", 3, Array(ids[20..<24]))]
        try box.write()
        UsbKeep.apart = box.folder
        let lib = try box.library(), top = UsbVolume.real(box.folder), out = CommandLine.arguments.last!

        func stick(_ name: String) throws -> UsbVolume {
            let url = top.appendingPathComponent("usb/" + name)
            try fm.createDirectory(at: url, withIntermediateDirectories: true)
            return UsbVolume(url: UsbVolume.real(url), name: name, free: UsbVolume.room(url))
        }
        func calm(_ round: UsbRound) {
            let quiet = { !round.usb.reading && !round.usb.checking && !round.usb.sync.reading && !round.members.contains { $0.usb.reading || $0.usb.sync.reading } }
            box.wait(30, quiet)
            if !quiet() {
                box.check("the USBs are read in time", false, round.members.map { "\($0.url.lastPathComponent) \($0.usb.reading) \($0.usb.checking) \($0.usb.sync.reading) \($0.usb.sync.problem)" }.joined(separator: " | "))
                look(out)
            }
            box.wait(0.05) { false }
        }
        func open(_ sticks: [UsbVolume]) -> UsbRound {
            let round = UsbRound(UsbModel(lib, view: false))
            round.solo.player = PlayerSetup()
            round.arrange(sticks)
            calm(round)
            return round
        }
        func member(_ round: UsbRound, _ stick: UsbVolume) -> UsbRound.Member { round.members.first { $0.url.path == stick.url.path }! }
        func save(_ round: UsbRound, _ name: String, _ size: NSSize = NSSize(width: 1040, height: 640), settings: StickPlace? = nil) throws {
            let view = VStack(spacing: 0) {
                HStack { Text("USB export").font(Theme.brand(20)); Spacer(); SmallButton("xmark", "Close") {} }.frame(height: 58).padding(.horizontal, 22)
                Rule()
                PlaylistManager(lib: lib, round: round, settings: settings).frame(width: size.width, height: size.height)
            }.background(.black).foregroundStyle(.white).preferredColorScheme(.dark).buttonStyle(.plain).font(.system(size: 13.5)).tint(.white)
            let rig = Rig(view, NSSize(width: size.width, height: size.height + 59))
            rig.settle(20)
            let area = rig.root.bounds.size
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(area.width * 2), pixelsHigh: Int(area.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = area
            rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        }
        func update(_ round: UsbRound) {
            guard round.ready else { return }
            round.ask()
            if round.asking { round.allow() }
            box.wait(60) { round.stage == .done }
        }
        func lists(_ stick: UsbVolume) -> [[String]] {
            (try? ManagerDestination.inspect(stick.url))?.tree.rows.map { $0.path + ["\($0.item.ids.count)"] } ?? []
        }
        func files(_ stick: UsbVolume) -> [String: Int] {
            var found = [String: Int]()
            for part in ["Contents", "PIONEER/USBANLZ"] {
                let root = stick.url.appendingPathComponent(part)
                for case let url as URL in fm.enumerator(at: root, includingPropertiesForKeys: [.fileSizeKey, .isRegularFileKey]) ?? .init() {
                    if let info = try? url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]), info.isRegularFile == true { found[part + url.path.dropFirst(root.path.count)] = info.fileSize }
                }
            }
            return found
        }

        let club = try stick("NU CLUB"), spare = try stick("NU SPARE")
        let first = open([club])
        box.check("one USB opens as before", !first.many && first.usb === first.solo && first.solo.location == club.url && first.solo.destination?.writable == true)
        first.solo.selected = ["21", "22"]
        calm(first)
        try save(first, "one-new")
        first.solo.start()
        box.wait(90) { !first.solo.busy }
        box.check("the export finished", first.solo.phase == .done(ejected: false), first.solo.status)
        first.solo.inspect(club.url)
        calm(first)
        try save(first, "one")
        first.arrange([club, spare])
        calm(first)
        box.check("a second USB joins the first", first.many && first.members.count == 2 && first.usb === member(first, club).usb, "\(first.members.count)")

        let round = open([club, spare])
        let a = member(round, club), b = member(round, spare)
        box.check("two USBs show two rows", round.many && round.rows.map(\.url) == [club.url, spare.url])
        box.check("a new USB is not chosen by itself", round.ticked == [a.id], "\(round.ticked)")
        box.check("each reads its own state", round.state(a) == "Up to date" && round.state(b) == "No library yet", round.state(a) + " | " + round.state(b))
        box.check("nothing to do yet", !round.ready && round.summary == "Up to date", round.summary)
        try save(round, "two-before")

        round.link(b, to: a)
        calm(round)
        box.check("the spare takes the playlists over", b.usb.selected == ["21", "22"] && round.sameAs(b) == "NU CLUB", "\(b.usb.selected)")
        box.check("both are chosen now", round.ticked == [a.id, b.id])
        box.check("only the spare has work", round.ready && round.going.map(\.id) == [b.id] && round.button == "Update NU SPARE", round.button)
        box.check("the partner cannot follow its own spare", round.offers(a).isEmpty)
        try save(round, "two-linked")
        a.usb.selected.insert("23")
        calm(round)
        box.check("a playlist for one is a playlist for both", b.usb.selected == ["21", "22", "23"] && round.button == "Update 2 USBs", "\(b.usb.selected) \(round.button)")
        box.check("each keeps its own numbers", round.state(a).hasPrefix("4 new") && round.state(b).hasPrefix("20 new"), round.state(a) + " | " + round.state(b))
        round.show(b)
        try save(round, "two-changes")
        try save(round, "two-settings", settings: StickPlace())
        round.ask()
        box.check("the first time asks once for all", round.asking && round.question.contains("Each USB"), round.question)
        round.allow()
        box.wait(120) { round.stage == .running || round.stage == .done }
        box.check("both run in one go", round.runs.count == 2, "\(round.runs.count)")
        box.wait(120) { round.stage == .done }
        box.check("both are ready", round.runs.allSatisfy(\.ready) && !lib.exportBusy, round.runs.map { "\(String(describing: $0.end))" }.joined(separator: " "))
        try save(round, "two-done")
        box.check("the same playlists are on both", lists(club) == lists(spare) && lists(club).count == 4, "\(lists(club)) \(lists(spare))")
        let (one, two) = (files(club), files(spare))
        box.check("the same files are on both", one == two && one.count >= 40, "\(one.count) \(two.count)")
        round.back()
        calm(round)
        box.check("back shows both up to date", round.stage == .idle && round.state(a) == "Up to date" && round.state(b) == "Up to date", round.state(a) + " | " + round.state(b))
        box.check("the pair stays", round.sameAs(b) == "NU CLUB" && round.ticked == [a.id, b.id] && !round.ready)
        try save(round, "two-same")

        let alone = open([spare])
        box.check("the spare alone still knows its partner", !alone.many && alone.usb.sync.stick?.like?.name == "NU CLUB" && alone.usb.selected == ["21", "22", "23"], "\(alone.usb.selected)")
        alone.usb.selected.insert("24")
        calm(alone)
        box.check("it can be updated alone", alone.usb.summary.hasPrefix("4 new"), alone.usb.summary)
        try save(alone, "spare-alone")
        alone.usb.askUpdate()
        box.wait(90) { alone.usb.phase != .idle && !alone.usb.busy }
        box.check("the spare is updated", alone.usb.phase == .done(ejected: false), alone.usb.status)
        let later = open([club, spare])
        let (c, d) = (member(later, club), member(later, spare))
        box.check("the partner catches up the next time", c.usb.selected.contains("24") && later.state(c).hasPrefix("4 new") && later.state(d) == "Up to date", later.state(c) + " | " + later.state(d))
        update(later)
        box.check("known USBs do not ask again", !later.asking && later.runs.count == 1 && later.runs[0].ready)
        box.check("and is the same again", lists(club) == lists(spare) && files(club) == files(spare))
        later.back()
        calm(later)
        later.link(d, to: nil)
        calm(later)
        box.check("own playlists end the pair", later.sameAs(d) == nil && d.usb.selected == ["21", "22", "23", "24"])
        c.usb.selected.remove("21")
        calm(later)
        box.check("then each goes its own way", d.usb.selected.contains("21") && later.state(c).contains("removed") && later.state(d) == "Up to date", later.state(c) + " | " + later.state(d))
        later.link(d, to: c)
        later.link(d, to: nil)
        calm(later)
        box.check("a mistaken pair can be taken back", d.usb.selected.contains("21") && later.state(d) == "Up to date", later.state(d))
        later.link(d, to: c)
        calm(later)
        later.ask()
        box.check("a pair that takes songs away asks", later.asking && later.question.contains("NU SPARE becomes the same as NU CLUB"), later.question)
        later.asking = false

        later.start()
        box.wait(60) { later.runs.contains { $0.progress.step.stage != "reading" } || later.stage == .done }
        later.cancel()
        box.wait(60) { later.stage == .done }
        let canceled = later.runs.allSatisfy { if case .canceled = $0.end { true } else { $0.ready } }
        box.check("cancel stops all", later.stage == .done && canceled, later.runs.map { "\(String(describing: $0.end))" }.joined(separator: " "))
        for stick in [club, spare] { box.check("nothing of ours is left on \(stick.name)", try! !fm.contentsOfDirectory(atPath: stick.url.path).contains { $0.hasPrefix(".nu-crate") }) }
        later.back()
        calm(later)
        update(later)
        box.check("and it can be done after that", later.runs.allSatisfy(\.ready) || later.runs.isEmpty)

        UsbModel.sent = [ids[21]]
        let sent = UsbRound(UsbModel(lib, view: true))
        sent.arrange([club, spare])
        calm(sent)
        let (e, f) = (member(sent, club), member(sent, spare))
        box.check("a sent song goes to the chosen pair", [e, f].allSatisfy { $0.usb.sync.songs == [ids[21]] && $0.usb.selected.contains(UsbSync.songs) })
        sent.toggle(e)
        sent.toggle(f)
        calm(sent)
        box.check("and to nobody else", [e, f].allSatisfy { !$0.usb.selected.contains(UsbSync.songs) } && sent.state(e) == "Up to date" && !sent.ready, sent.state(e))

        let twin = try stick("NU CLUB 1"), big = try stick("AFTERHOURS"), old = try stick("WAREHOUSE")
        let five = open([club, spare, twin, big, old])
        let rows = five.rows
        box.check("five USBs, the spare under its partner", rows.map(\.url.lastPathComponent) == ["AFTERHOURS", "NU CLUB", "NU SPARE", "NU CLUB 1", "WAREHOUSE"], "\(rows.map(\.url.lastPathComponent))")
        five.link(member(five, twin), to: member(five, club))
        member(five, big).usb.selected = ["22", "24"]
        member(five, old).usb.selected = ["21"]
        five.toggle(member(five, big))
        five.toggle(member(five, old))
        calm(five)
        five.show(member(five, club))
        let short = """
        {"token":"a","new":8,"changed":0,"removed":0,"listsNew":1,"listsChanged":0,"listsRemoved":0,"bytes":1200000000,"short":812000000,"kept":[],"problems":{},"limited":[],"split":false,"settings":false,"empty":false}
        """
        let real = member(five, old).usb.sync.seen
        member(five, old).usb.sync.seen = try JSONDecoder().decode(UsbSeen.self, from: Data(short.utf8))
        box.check("a full one is left out by name", five.message == "WAREHOUSE is left out" && !five.going.contains { $0.url == old.url }, five.message)
        try save(five, "five-before")
        try save(five, "five-small", NSSize(width: 960, height: 520))
        member(five, old).usb.sync.seen = real
        let gone = big.url.appendingPathExtension("away")
        five.ask()
        if five.asking { five.allow() }
        box.wait(20) { five.stage == .running }
        let steps: [ExportProgress] = [.init(stage: "writing", done: 3, total: 12, title: "", part: 0.62), .init(stage: "writing", done: 2, total: 12, title: "", part: 0.31),
                                       .init(stage: "preparing", done: 7, total: 24, title: "", part: 0.12), .init(stage: "verifying", done: 0, total: 0, title: "", part: 0.97)]
        try? fm.moveItem(at: big.url, to: gone)
        box.wait(60) { five.stage == .done }
        let ends = five.runs.map { "\($0.name) \(String(describing: $0.end).prefix(60))" }
        box.check("one that is gone stops alone", five.runs.filter(\.ready).count == five.runs.count - 1, "\(ends)")
        print("END", five.runs.compactMap { if case .failed(let why) = $0.end { why } else { nil } })
        try save(five, "five-done")
        let live = UsbRound(UsbModel(lib, view: false))
        live.arrange([club, spare, twin, old])
        calm(live)
        live.show(steps, ready: real)
        try save(live, "five-running")
        try? fm.moveItem(at: gone, to: big.url)

        box.finish()
    }

    static func look(_ out: String) {
        let me = ProcessInfo.processInfo.processIdentifier
        func run(_ words: [String]) -> String {
            let p = Process(), pipe = Pipe()
            p.executableURL = URL(fileURLWithPath: words[0])
            p.arguments = Array(words.dropFirst())
            p.standardOutput = pipe
            p.standardError = FileHandle.nullDevice
            try? p.run()
            let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            p.waitUntilExit()
            return text
        }
        let mine = run(["/bin/ps", "-axo", "pid=,ppid=,etime=,command="]).split(separator: "\n").filter { $0.split(separator: " ").dropFirst().first == "\(me)" }
        print("CHILDREN", mine.map { String($0.prefix(200)) })
        _ = run(["/usr/bin/sample", "\(me)", "1", "-file", "\(out)-stuck.txt"])
        for (n, line) in mine.prefix(3).enumerated() where !line.contains("/bin/ps") {
            if let pid = line.split(separator: " ").first { _ = run(["/usr/bin/sample", String(pid), "1", "-file", "\(out)-stuck-\(n).txt"]) }
        }
    }

    static func tone(_ url: URL, seed: UInt32) throws {
        var data = Data(), state = seed &* 2_654_435_769 | 1
        let frames: UInt32 = 88_200
        func add<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: "RIFF".utf8); add(frames * 4 + 36); data.append(contentsOf: "WAVEfmt ".utf8)
        add(UInt32(16)); add(UInt16(1)); add(UInt16(2)); add(UInt32(44_100)); add(UInt32(176_400)); add(UInt16(4)); add(UInt16(16))
        data.append(contentsOf: "data".utf8); add(frames * 4)
        for i in 0..<frames {
            state ^= state << 13; state ^= state >> 17; state ^= state << 5
            let level: UInt32 = i % 22_050 < 2_000 ? 9_000 : 900
            let value = Int16(truncatingIfNeeded: Int32(state % (2 * level)) - Int32(level))
            add(value); add(value)
        }
        try data.write(to: url)
    }
}

extension UsbRound {
    func show(_ steps: [ExportProgress], ready: UsbSeen?) {
        let runs = zip(rows, steps).map { row, step in
            let run = UsbRun(row.id, row.url, name(row))
            run.progress.step = step
            return run
        }
        if let ready { runs.first?.end = .ready(ready) }
        pose(runs)
    }
}

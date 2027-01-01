import AppKit
import SwiftUI
import StudioKit

@main struct UsbUpdateBench {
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
        let lib = try box.library()
        let stick = UsbVolume.real(box.folder).appendingPathComponent("NU CLUB")
        try fm.createDirectory(at: stick, withIntermediateDirectories: true)
        let out = CommandLine.arguments.last!

        func calm(_ usb: UsbModel) { box.wait(60) { !usb.reading && !usb.checking && !usb.sync.reading } }
        func save(_ usb: UsbModel, _ name: String, _ size: NSSize = NSSize(width: 1040, height: 640)) throws {
            let view = VStack(spacing: 0) {
                HStack { Text("USB export").font(Theme.brand(20)); Spacer(); SmallButton("xmark", "Close") {} }.frame(height: 58).padding(.horizontal, 22)
                Rule()
                PlaylistManager(lib: lib, usb: usb).frame(width: size.width, height: size.height)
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
        func update(_ usb: UsbModel) {
            usb.startUpdate()
            box.wait(90) { !usb.busy }
        }

        func shelf(_ id: String, _ name: String, _ parent: String, _ order: Int, _ ids: [String], _ kind: Int = 0) -> Shelf {
            Shelf(id: id, name: name, parent: parent, order: order, kind: kind, ids: ids, unavailable: false)
        }
        let held = ManagerTree([shelf("1", "Sets", "root", 0, [], 1), shelf("2", "Warm up", "1", 0, ["a", "b"]), shelf("3", "Old", "root", 1, ["z"])])
        let mine = ManagerTree([shelf("20", "Sets", "root", 1, [], 1), shelf("21", "Warm up", "20", 1, ["a", "b", "c"]), shelf("22", "Late", "20", 2, ["d"]), shelf("30", "Club", "root", 2, [], 1), shelf("31", "Dub", "30", 1, ["e"])])
        let both = ManagerComing(held, mine, matched: ["21": "2"], diff: ManagerDiff(mine, held))
        let shown = both.tree.rows.map { "\($0.ancestors.count) \($0.name) \($0.item.ids.count) \(both.marks[$0.id]?.text ?? "-")" }
        box.check("new playlists stand in their folders", shown == ["0 Sets 0 -", "1 Warm up 3 Changed", "1 Late 1 New", "0 Old 1 Only on the USB", "0 Club 0 -", "1 Dub 1 New"], "\(shown)")
        box.check("a blank USB has no marks", ManagerComing(ManagerTree(), mine, matched: [:], diff: nil).marks.isEmpty)
        box.check("nothing chosen leaves the USB as it is", ManagerComing(held, ManagerTree(), matched: [:], diff: nil).tree.rows.map(\.id) == held.rows.map(\.id))

        let first = UsbModel(lib, view: false)
        first.player = PlayerSetup()
        first.selected = ["21", "22"]
        first.inspect(stick)
        calm(first)
        box.check("a blank folder still gets a full export", first.ready && !first.sync.on, first.message)
        first.start()
        box.wait(90) { !first.busy }
        box.check("the export finished", first.phase == .done(ejected: false), first.status)

        let usb = UsbModel(lib, view: false)
        usb.player = PlayerSetup()
        usb.selected = ["23"]
        usb.inspect(stick)
        calm(usb)
        box.check("a stick with a library opens for updates", usb.sync.on, usb.message)
        box.check("its own playlists are ticked", usb.selected == ["21", "22"], "\(usb.selected)")
        box.check("nothing differs right after an export", usb.sync.seen?.empty == true && usb.summary == "Up to date" && !usb.updates, usb.summary + usb.message)
        try save(usb, "same")

        usb.selected.insert("24")
        usb.selected.remove("21")
        calm(usb)
        box.check("the line names what will happen", usb.summary.hasPrefix("4 new, 6 removed"), usb.summary)
        let inspection = UsbInspection(destination: stick.path, key: usb.sync.stick?.key)
        var checked: UsbInspection.Report?, fault: String?
        let line = ExportLine()
        Task {
            do { checked = try await inspection.check(line) { _ in } }
            catch { fault = error.localizedDescription }
        }
        box.wait(60) { checked != nil || fault != nil }
        line.cancel()
        box.check("USB check reads both original libraries independently of the pending selection",
                  checked?.issues == 0 && checked?.catalogs.map(\.tracks) == [16, 16] && checked?.catalogs.map(\.playlists) == [2, 2],
                  fault ?? "\(String(describing: checked))")
        box.check("the button is ready", usb.updates)
        box.check("the row on the stick shows it goes", usb.destination!.tree.rows.contains { $0.name == "Warm up" && usb.leaving($0) })
        let coming = ManagerComing(usb.destination!.tree, usb.plan.tree, matched: usb.sync.stick!.matched.mapValues(String.init), diff: usb.diff)
        let new = coming.tree.rows.first { $0.name == "New finds" }, stays = coming.tree.rows.first { $0.name == "Peak time" }
        box.check("the right side shows what will be on it", coming.tree.leaves == 3 && new.map { coming.marks[$0.id]?.text == "New" && $0.item.ids.count == 4 } == true && stays.map { coming.marks[$0.id] == nil } == true, "\(coming.marks)")
        try save(usb, "changes")
        usb.askUpdate()
        box.check("the first update asks", usb.sync.asking && usb.phase == .idle)
        usb.allow()
        box.wait(90) { usb.phase != .idle && !usb.busy }
        box.check("the update finished", usb.phase == .done(ejected: false), usb.status)
        try save(usb, "done")
        usb.inspect(stick)
        calm(usb)
        box.check("the choice is remembered", usb.selected == ["22", "24"] && usb.summary == "Up to date", "\(usb.selected) \(usb.summary)")

        UsbModel.sent = [ids[17]]
        let sent = UsbModel(lib, view: true)
        sent.player = PlayerSetup()
        sent.inspect(stick)
        calm(sent)
        box.check("a song can be sent on its own", sent.summary.hasPrefix("1 new") && sent.selected.contains(UsbSync.songs), sent.summary)
        try save(sent, "single")
        sent.askUpdate()
        box.check("a known stick does not ask again", !sent.sync.asking && sent.busy)
        box.wait(90) { !sent.busy }
        box.check("the song arrived", sent.phase == .done(ejected: false), sent.status)

        UsbModel.withheld = [ids[8], ids[17]]
        let less = UsbModel(lib, view: false)
        less.player = PlayerSetup()
        less.inspect(stick)
        calm(less)
        box.check("songs can be taken off", less.summary.hasPrefix("2 removed"), less.summary)
        try save(less, "less")
        update(less)
        box.check("they are gone", less.phase == .done(ejected: false), less.status)

        let last = UsbModel(lib, view: false)
        last.player = PlayerSetup()
        last.inspect(stick)
        calm(last)
        let row = last.destination!.tree.rows.first { $0.name == "New finds" }!
        last.remove(row)
        calm(last)
        box.check("remove from the stick clears the tick", last.leaving(row) && !last.selected.contains("24") && last.summary.hasPrefix("4 removed"), last.summary)
        last.remove(row)
        calm(last)
        box.check("and back", !last.leaving(row) && last.selected.contains("24") && last.summary == "Up to date", last.summary)
        last.selected.insert("23")
        calm(last)
        last.askUpdate()
        box.wait(60) { last.progress.step.stage == "preparing" || !last.busy }
        last.cancel()
        box.wait(60) { !last.busy }
        calm(last)
        box.check("a canceled update leaves the stick alone", last.phase == .idle && last.status.hasPrefix("Update canceled") && last.updates, last.status)
        box.check("nothing of ours is left on it", try! !fm.contentsOfDirectory(atPath: stick.path).contains { $0.hasPrefix(".nu-crate") })

        let seen = """
        {"token":"a","new":12,"changed":4,"removed":3,"listsNew":1,"listsChanged":2,"listsRemoved":0,"bytes":1200000000,"short":0,
        "kept":[{"id":"\(ids[1])","cues":[{},{},{}],"grid":false,"rating":null,"color":null},{"id":"\(ids[2])","cues":null,"grid":false,"rating":5,"color":null}],
        "problems":{"missing":[{"id":"\(ids[3])","note":"File not found"}]},"limited":["\(ids[4])"],"split":false,"settings":false,"empty":false}
        """
        last.sync.seen = try JSONDecoder().decode(UsbSeen.self, from: Data(seen.utf8))
        last.status = ""
        box.check("the line reads as agreed", last.summary == "12 new, 4 changed, 3 removed   ·   " + Int64(1_200_000_000).formatted(.byteCount(style: .file)), last.summary)
        try save(last, "notes")
        try save(last, "small", NSSize(width: 960, height: 520))
        last.phase = .running
        last.progress.stopping = false
        last.progress.step = ExportProgress(stage: "writing", done: 3, total: 12, title: "Night song 3", part: 0.44)
        try save(last, "running")
        box.finish()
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

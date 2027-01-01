import AppKit
import SwiftUI
import StudioKit

@main struct UsbSettingsBench {
    static let files: [(String, String, String, Bool, String)] = [
        ("DEVSETTING.DAT", "PIONEER DJ", "7.0.2", false, "7856341201000000010101010201000000000000000000000000000000000000"),
        ("MYSETTING.DAT", "PIONEER", "0.001", false, "78563412020000008183818881018281810101018280818180808000008100008181818181800000"),
        ("MYSETTING2.DAT", "PIONEER", "0.001", false, "81808383818080000000808185000000000000000000000000000000000000000000000000000000"),
        ("DJMMYSETTING.DAT", "PioneerDJ", "1.000", true, "78563412010000002000000081828080818180818080858280" + String(repeating: "00", count: 27)),
        ("djprofile.nxs", "Example", "", true, String(repeating: "00", count: 52)),
    ]
    static func bytes(_ hex: String) -> Data { Data(stride(from: 0, to: hex.count, by: 2).map { UInt8(hex.dropFirst($0).prefix(2), radix: 16)! }) }
    static func crc(_ data: Data) -> UInt16 {
        data.reduce(0) { sum, byte in (0..<8).reduce(sum ^ UInt16(byte) << 8) { now, _ in now << 1 ^ (now & 0x8000 == 0 ? 0 : 0x1021) } }
    }
    static func file(_ brand: String, _ version: String, _ whole: Bool, _ body: Data) -> Data {
        var out = Data([0x60, 0, 0, 0])
        for name in [brand, "rekordbox", version] { out += Data(name.utf8) + Data(count: 32 - name.utf8.count) }
        out += Data([UInt8(body.count), 0, 0, 0]) + body
        let sum = crc(whole ? out : body)
        return out + Data([UInt8(sum & 255), UInt8(sum >> 8), 0, 0])
    }
    @MainActor static func place(_ folder: URL, _ change: [String: (Int, UInt8)] = [:]) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for (name, brand, version, whole, body) in files {
            var body = bytes(body)
            if let (at, byte) = change[name] { body[at] = byte }
            try file(brand, version, whole, body).write(to: folder.appendingPathComponent(name))
        }
    }
    static func menus(_ cats: [String], _ sorts: [String], _ column: String?) -> Data {
        try! JSONSerialization.data(withJSONObject: ["version": 1, "categories": cats, "sorts": sorts, "column": column as Any? ?? NSNull(), "colors": ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Closing"]] as [String: Any])
    }
    static let cats = ["ARTIST", "ALBUM", "TRACK", "KEY", "PLAYLIST", "HISTORY", "SEARCH", "MATCHING", "FOLDER", "DATE ADDED"]
    static let sorts = ["DEFAULT", "ALPHABET", "ARTIST", "ALBUM", "BPM", "RATING", "KEY"]

    @MainActor static func main() async throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        for key in [DeviceMenus.key, PlayerSetup.key] { saved.removeObject(forKey: key) }
        defer { for key in [DeviceMenus.key, PlayerSetup.key] { saved.removeObject(forKey: key) }; saved.removePersistentDomain(forName: domain) }
        let f = try Fixture(24)
        let mac = f.folder.appendingPathComponent("rekordbox6"), device = f.folder.appendingPathComponent("device.json")
        try place(mac)
        try menus(cats, sorts, nil).write(to: device)
        let lib = try f.library()
        lib.choose("10")
        func fresh(_ folder: URL?, _ library: URL = device) -> StickSettings { StickSettings(library: library, folder: folder, saves: true) }
        lib.stick = fresh(mac)
        if words.first == "export" { try await export(f, lib, mac, words[1], own: words.contains("mac") ? words.last : nil); f.finish() }
        let out = words.first ?? "x"
        func picture(_ stand: Stand, _ name: String) { if out != "x" { stand.shot(out, name) } }

        let page = Stand(StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), NSHostingView(rootView: StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())).fittingSize)
        page.press("USB", wait: 0.5)
        let stick = lib.stick
        func said(_ stand: Stand) -> String { stand.value("Preview on the player") ?? "" }
        func turned(_ stand: Stand, _ label: String) -> String {
            stand.find(label).flatMap { $0.perform(NSSelectorFromString("accessibilityValue"))?.takeUnretainedValue() }.map { "\($0)" } ?? "nothing"
        }
        page.expect("the page follows Rekordbox", stick.found && !stick.changed && stick.origin == "From Rekordbox")
        page.expect("categories and sorting come from Rekordbox", stick.menus == DeviceMenus(cats: cats, sorts: sorts, column: ""), "\(stick.menus)")
        page.expect("the drawing shows them", said(page) == "Artist, Album, Track, Key, Playlist, History, Search, Matching, Folder, Date added", said(page))
        page.expect("nothing to take back", page.find("Use Rekordbox's settings") == nil && page.find("Reset this page") == nil)
        picture(page, "page-browse")
        page.press("Player settings Sort"); picture(page, "page-sort")
        page.expect("sorting in the drawing", said(page).hasPrefix("Default, Alphabet"), said(page))
        page.press("Player settings Screen"); picture(page, "page-screen")
        page.expect("the screen is set as in Rekordbox", stick.screen && stick.display == .init(waveform: "blue", playhead: "center", key: "alphanumeric", overview: "half"))
        page.press("Color names", wait: 0.5); picture(page, "page-colors")
        page.expect("color names from Rekordbox", stick.names.last == "Closing")
        page.press("Player settings My Settings"); picture(page, "page-mine")
        for (group, name) in [("Playing", "playing"), ("Display", "display"), ("Lights", "lights"), ("Mixer", "mixer"), ("Mixer brightness", "mixer-lights")] {
            page.press(group, wait: 0.5); picture(page, "page-" + name)
        }
        page.press("Playing", wait: 0.4)
        for field in StickSettings.fields { page.expect("\(field.name) is known", stick.value(field.id) != nil) }
        page.expect("fields", StickSettings.fields.count == 46, "\(StickSettings.fields.count)")

        lib.panel = .manager
        let usb = UsbModel(lib, view: false)
        let blank = ManagerDestination.Catalog(name: "NU USB", format: "Empty", tracks: 0, lists: [], warnings: [])
        func sheet(_ usb: UsbModel, _ size: NSSize) -> Stand {
            Stand(VStack(spacing: 0) {
                HStack { Text("USB export").font(Theme.brand(20)); Spacer() }.frame(height: 58).padding(.horizontal, 22)
                Rule()
                PlaylistManager(lib: lib, usb: usb)
            }.background(.black).foregroundStyle(.white).preferredColorScheme(.dark).buttonStyle(.plain).font(.system(size: 13.5)).tint(.white), size)
        }
        usb.selected = ["10", "11"]
        usb.location = URL(fileURLWithPath: "/Volumes/NU USB")
        usb.destination = ManagerDestination(url: usb.location!, library: blank, tree: ManagerTree(), probe: DeviceInfo(name: "NU USB", identity: "test", filesystem: "exfat", freeBytes: 58_000_000_000), blocked: nil, free: 58_000_000_000)
        let window = sheet(usb, NSSize(width: 1040, height: 699))
        window.expect("the export window opens without settings", window.find("Player settings Sort") == nil && window.find("USB settings and more") != nil)
        picture(window, "export-folded")
        func at(_ stand: Stand, _ label: String) -> NSRect? {
            guard let hit = stand.find(label) else { return nil }
            typealias Frame = @convention(c) (NSObject, Selector) -> NSRect
            let s = NSSelectorFromString("accessibilityFrame")
            return unsafeBitCast(hit.method(for: s), to: Frame.self)(hit, s)
        }
        let still = ["Clear", "Export to NU USB"], before = still.map { at(window, $0) }
        window.expect("the menu opens them", act(window.find("USB settings and more"), "USB settings")); window.pump(0.6)
        window.expect("in place of the USB", window.find("Player settings Sort") != nil && window.find("USB settings and more") == nil && window.value("Back from USB settings") == "From Rekordbox", window.value("Back from USB settings") ?? "")
        window.expect("all parts are there", before.allSatisfy { $0 != nil }, "\(before)")
        window.expect("and nothing else moves", still.map { at(window, $0) } == before, "\(zip(still, zip(before, still.map { at(window, $0) })).filter { $0.1.0 != $0.1.1 })")
        picture(window, "export-browse")
        window.press("Player settings My Settings"); window.press("Playing", wait: 0.5); picture(window, "export-playing")
        window.press("Mixer", wait: 0.5); picture(window, "export-mixer"); window.press("Playing", wait: 0.5)

        window.press("Quantize")
        window.expect("a switch in the window reaches the page", stick.value("quantize") == "off" && turned(page, "Quantize") == "0", turned(page, "Quantize"))
        page.expect("its value is the user's own", stick.changed && stick.origin == "Changed here" && stick.player.own == ["quantize": "off"], "\(stick.player.own)")
        page.press("Sync")
        page.expect("a switch on the page reaches the window", turned(window, "Sync") == "0" && stick.value("sync") == "off")
        page.press("Quantize")
        page.expect("back to Rekordbox's value follows again", stick.player.own == ["sync": "off"], "\(stick.player.own)")
        page.press("AIFF conversion for older players")
        window.expect("converting is one choice", stick.player.convert && usb.player.convert && turned(window, "AIFF conversion for older players") == "1", turned(window, "AIFF conversion for older players"))
        stick.menus.cats.swapAt(0, 4); window.pump(0.3)
        stick.set("waveform", "threeBand"); stick.player.background = 5; window.pump(0.4)
        window.press("Player settings Browse"); picture(window, "export-changed")
        page.expect("the drawing answers at once", said(window).hasPrefix("Playlist, Album"), said(window))
        page.expect("saved", saved.data(forKey: DeviceMenus.key) != nil && saved.data(forKey: PlayerSetup.key) != nil)
        window.expect("the title knows", window.value("Back from USB settings") == "Changed here", window.value("Back from USB settings") ?? "")
        window.press("Back from USB settings", wait: 0.5)
        window.expect("and back", window.find("Player settings Sort") == nil && window.find("USB settings and more") != nil)

        try place(mac, ["MYSETTING.DAT": (9, 0x81), "DJMMYSETTING.DAT": (13, 0x80), "MYSETTING2.DAT": (12, 0xee)])
        stick.look(); page.pump(0.2)
        page.expect("Rekordbox changed, own values stay", stick.value("sync") == "off" && stick.value("lcd") == "1" && stick.value("crossfader") == "constant" && stick.menus.cats.first == "PLAYLIST" && stick.menus.sorts == sorts)
        page.press("Player settings My Settings"); page.press("Playing", wait: 0.4)
        page.expect("a value without a name is kept as it is", stick.value("jump") == nil && page.value("Beat jump beat value") == "As in Rekordbox", page.value("Beat jump beat value") ?? "nothing")
        picture(page, "page-changed")
        let again = fresh(mac); again.look()
        page.expect("own values survive a restart", again.own.player == stick.own.player && again.menus == stick.menus && again.settled == stick.settled)
        page.press("Use Rekordbox's settings", wait: 0.4)
        page.expect("one button goes back", !stick.changed && stick.menus.cats == cats && stick.value("sync") == "on" && stick.player.convert && saved.object(forKey: DeviceMenus.key) == nil)
        page.press("Undo", wait: 0.4)
        page.expect("and can be undone", stick.changed && stick.value("sync") == "off" && stick.menus.cats.first == "PLAYLIST")
        page.press("Reset this page", wait: 0.4)
        page.expect("the page resets like the others", !stick.changed && !stick.player.convert && saved.object(forKey: PlayerSetup.key) == nil && page.find("Reset this page") == nil && page.find("Undo") != nil, "\(stick.changed) \(stick.player.convert) \(saved.object(forKey: PlayerSetup.key) as Any)")
        page.press("Undo", wait: 0.4)
        page.expect("with undo", stick.changed && stick.player.convert && stick.player.background == 5)
        stick.own = .init(false)

        try Data("damaged".utf8).write(to: mac.appendingPathComponent("MYSETTING.DAT"))
        try Data("{".utf8).write(to: device)
        stick.look()
        page.expect("a damaged file falls back to the usual values", stick.found && stick.value("quantize") == "on" && stick.value("crossfader") == "constant" && stick.menus == DeviceMenus(), "\(stick.menus)")
        let none = fresh(f.folder.appendingPathComponent("nothing"), f.folder.appendingPathComponent("none.json")); none.look()
        page.expect("without Rekordbox nothing changes from before", !none.found && !none.screen && !none.sends && none.settled.files.isEmpty && none.menus == DeviceMenus() && none.names == ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"])
        lib.stick = none
        let bare = Stand(StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), page.rig.root.bounds.size)
        bare.press("USB"); bare.press("Player settings My Settings"); picture(bare, "page-without")
        bare.expect("nothing is set until asked", bare.find("Playing") == nil)
        bare.press("My Settings Set here"); bare.press("Playing", wait: 0.4)
        bare.expect("then the usual values", none.sends && none.settled.files.count == 3 && none.value("quantize") == "on", "\(none.settled.files.keys.sorted())")

        saved.set(Data(#"{"cats":["KEY","BPM"],"sorts":["BPM"],"column":"ARTIST"}"#.utf8), forKey: DeviceMenus.key)
        saved.set(Data(#"{"custom":true,"display":{"waveform":"rgb","playhead":"left","key":"classic","overview":"full"},"convert":true,"saved":{"name":"Club USB","date":0,"files":{}}}"#.utf8), forKey: PlayerSetup.key)
        try place(mac); try menus(cats, sorts, "BPM").write(to: device)
        let old = fresh(mac); old.look()
        page.expect("what was set before this version stays", old.menus == DeviceMenus(cats: ["KEY", "BPM"], sorts: ["BPM"], column: "ARTIST") && old.display == .init(waveform: "rgb", playhead: "left", key: "classic", overview: "full") && old.player.convert && old.player.saved?.name == "Club USB")
        let third = fresh(mac); third.saves = false; third.set("waveform", "threeBand"); third.set("overview", "full")
        let looks = Stand(VStack(spacing: 14) {
            ForEach([old, third].indices, id: \.self) { n in PlayerScreen(place: StickPlace(page: .display), stick: [old, third][n], name: "crate", tracks: lib.rows.prefix(8).compactMap { lib.tracks[$0] }, known: lib.catalog.facts) }
        }.padding(20).background(.black).preferredColorScheme(.dark), NSSize(width: 687, height: 506))
        picture(looks, "looks")
        saved.set(Data(#"{"custom":false,"display":{"waveform":"rgb","playhead":"left","key":"classic","overview":"full"},"convert":false}"#.utf8), forKey: PlayerSetup.key)
        saved.set(Data("[]".utf8), forKey: DeviceMenus.key)
        let unset = fresh(mac); unset.look()
        page.expect("and what was never set follows Rekordbox", !unset.changed && unset.display?.waveform == "blue" && unset.menus == DeviceMenus(cats: cats, sorts: sorts, column: "BPM"))
        for key in [DeviceMenus.key, PlayerSetup.key] { saved.removeObject(forKey: key) }

        lib.stick = unset
        let tight = sheet(UsbModel(lib, view: false), NSSize(width: 960, height: 520))
        picture(tight, "small-folded")
        _ = act(tight.find("USB settings and more"), "USB settings"); tight.pump(0.5); picture(tight, "small-browse")
        tight.press("Player settings Screen", wait: 0.4); picture(tight, "small-screen")
        tight.press("Player settings My Settings", wait: 0.4); picture(tight, "small-mine")
        tight.press("Mixer", wait: 0.5); picture(tight, "small-mixer")
        let low = Stand(SettingsView(lib: lib).background(.black).foregroundStyle(.white).preferredColorScheme(.dark).buttonStyle(.plain).font(.system(size: 13.5)).tint(.white), NSSize(width: 880, height: 560))
        low.press("USB", wait: 0.5); picture(low, "low-page")

        let start = CACurrentMediaTime()
        for _ in 0..<200 { unset.look() }
        print("look unchanged \(((CACurrentMediaTime() - start) * 5000).rounded() / 1000) ms")
        let change = CACurrentMediaTime()
        for n in 0..<200 { unset.set("lcd", n % 2 == 0 ? "2" : "4") }
        print("one change \(((CACurrentMediaTime() - change) * 5000).rounded() / 1000) ms")
        let failed = page.failed + window.failed + bare.failed + tight.failed + low.failed
        try? FileManager.default.removeItem(at: f.folder)
        for key in [DeviceMenus.key, PlayerSetup.key] { saved.removeObject(forKey: key) }
        print(failed == 0 ? "ALL PASS" : "\(failed) FAILED")
        exit(failed == 0 ? 0 : 1)
    }

    @MainActor static func export(_ f: Fixture, _ lib: Library, _ mac: URL, _ out: String, own: String?) async throws {
        let fm = FileManager.default, root = URL(fileURLWithPath: out, isDirectory: true)
        try? fm.removeItem(at: root)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        let source = own == nil ? mac : StickSettings.rekordbox
        if let own { lib.stick = StickSettings(library: URL(fileURLWithPath: own), folder: source, saves: false) }
        let stick = lib.stick
        stick.look()
        f.check("settings found", stick.found && stick.screen && stick.sends)
        func write(_ name: String) async throws -> URL {
            let url = root.appendingPathComponent(name)
            try fm.createDirectory(at: url, withIntermediateDirectories: true)
            let usb = UsbModel(lib, view: false)
            usb.selected = ["11"]
            usb.inspect(url)
            func settled() async throws {
                try await Task.sleep(for: .milliseconds(200))
                for _ in 0..<1500 where usb.reading || usb.checking { try await Task.sleep(for: .milliseconds(20)) }
            }
            try await settled()
            for kind in UsbProblem.allCases where kind.blocks && usb.problems[kind] != nil { usb.leaveOut(kind) }
            try await settled()
            usb.start()
            while usb.busy { try await Task.sleep(for: .milliseconds(20)) }
            f.check("\(name) exported", usb.phase == .done(ejected: false), usb.status)
            return url.appendingPathComponent("PIONEER")
        }
        let plain = try await write("follow")
        for (name, _, _, _, _) in files {
            let a = try? Data(contentsOf: source.appendingPathComponent(name)), b = try? Data(contentsOf: plain.appendingPathComponent(name))
            f.check("\(name) is Rekordbox's file byte for byte", a != nil && a == b, "\(a?.count ?? 0) \(b?.count ?? 0)")
        }
        let extra = try fm.contentsOfDirectory(atPath: plain.path).filter { $0.uppercased().contains("SETTING") || $0.hasSuffix(".nxs") }.sorted()
        f.check("and no other settings files", extra == files.map(\.0).sorted(), "\(extra)")
        try JSONSerialization.data(withJSONObject: ["categories": stick.menus.cats, "sorts": stick.menus.sorts, "column": stick.menus.column, "background": 0, "colors": stick.names]).write(to: root.appendingPathComponent("follow.json"))
        guard own == nil else { return }
        stick.menus = DeviceMenus(cats: ["SEARCH", "FILE NAME", "KEY"], sorts: ["DJ PLAY COUNT", "BPM"], column: "LABEL")
        stick.set("waveform", "rgb"); stick.set("crossfader", "slow"); stick.set("language", "da")
        stick.player.background = 3; stick.names[0] = "Warm up"
        let mine = try await write("own")
        for (name, brand, version, whole, body) in files {
            var body = bytes(body)
            switch name {
            case "DEVSETTING.DAT": body[10] = 3
            case "MYSETTING.DAT": body[12] = 0x90
            case "DJMMYSETTING.DAT": body[13] = 0x81
            default: break
            }
            f.check("\(name) carries only the change", (try? Data(contentsOf: mine.appendingPathComponent(name))) == file(brand, version, whole, body))
        }
        try JSONSerialization.data(withJSONObject: ["categories": stick.menus.cats, "sorts": stick.menus.sorts, "column": stick.menus.column, "background": 3, "colors": stick.names]).write(to: root.appendingPathComponent("own.json"))
        stick.screen = false; stick.sends = false
        let left = try await write("left")
        let none = try fm.contentsOfDirectory(atPath: left.path).filter { $0.uppercased().contains("SETTING") || $0.hasSuffix(".nxs") }
        f.check("left as on the player writes no settings file", none.isEmpty, "\(none)")
        stick.own = .init(false)
    }
}

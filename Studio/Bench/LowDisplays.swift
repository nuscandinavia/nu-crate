import AppKit
import SwiftUI
import StudioKit

@main struct LowDisplays {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard, out = CommandLine.arguments.last!
        saved.removePersistentDomain(forName: domain)
        let home = try Fixture(60)
        for (n, bpm) in [124.0, 126, 122, 128].enumerated() {
            let id = "\(3001 + n)", beats = (0..<Int(180 * bpm / 60)).map { 0.2 + Double($0) * 60 / bpm }
            home.tracks.insert(home.track(id, n).merging(["title": ["Night Drive", "Second Floor", "Low Tide", "Open Air"][n], "path": try home.drums(id, 180, beats), "duration": 180, "bpm": bpm, "first": 0.2,
                                                          "hot": ["A": beats[16], "B": beats[64], "C": beats[128]], "memory": [beats[0], beats[64], beats[192]]]) { $1 }, at: n)
        }
        for depth in 0..<6 { home.lists.append(home.shelf("\(40 + depth)", "Folder number \(depth + 1)", []).merging(["kind": 1, "parent": depth == 0 ? "root" : "\(39 + depth)"]) { $1 }) }
        home.lists.append(home.shelf("50", "Warehouse closing set", ["3001"]).merging(["parent": "45"]) { $1 })
        home.lists.append(home.shelf("51", "  ", ["3001", "3002"]))
        home.lists.append(home.shelf("52", "", []))
        home.lists.append(home.shelf("200001", "Hidden", ["3001"]))
        try home.write()
        let lib = try home.library()
        lib.choose("all")
        let branches = Sidebar.tree(lib.lists, ["40", "41", "42", "43", "44", "45"])
        home.check("the sidebar opens six levels", branches.first { $0.id == "50" }?.depth == 6 && branches.first { $0.id == "51" }?.list.shown == "Untitled")
        home.check("a blank one with songs has a row, an empty one stays a line", branches.first { $0.id == "51" }?.rule == false && branches.first { $0.id == "52" }?.rule == true)
        home.check("the hidden one stays hidden", !branches.contains { $0.id == "200001" })
        home.check("the first three levels stand where they did", (0...2).map(Sidebar.inset) == [12, 26, 40] && Sidebar.inset(6) == 64)
        for (width, height) in [(1280.0, 696.0), (1440, 796), (1440, 900), (1480, 946)] {
            DeckRoom.shared.height = height
            for count in [2, 4] {
                lib.setCount(count)
                for n in 1...count { lib.load("\(3000 + n)", to: n) }
                for shape in [WaveShape.half, .full] {
                    saved.set(shape.rawValue, forKey: WaveShape.key)
                    let sizes = DeckSizes(count, shape), name = "\(Int(width))x\(Int(height)), \(count) decks, \(shape.rawValue)"
                    let rig = Rig(StudioHome(lib: lib), NSSize(width: width, height: height))
                    lib.opened = ["40", "41", "42", "43", "44", "45"]
                    rig.settle(10)
                    home.wait(12) { lib.visible.allSatisfy { $0.waveReady || $0.error != nil } }
                    rig.settle(20)
                    let least = (rig.root as NSView).fittingSize
                    home.check(name + " fits", least.height <= height + 0.5 && DeckRoom.shared.least(sizes) <= height, "\(least) \(DeckRoom.shared.least(sizes))")
                    if height == 946 {
                        let rows = CGFloat(SoundLayout.now.filter { $0 }.count) * 28, half = shape == .half && count == 2
                        home.check(name + " is as before", sizes.lane == (count == 4 ? 55 : 95) && sizes.strip == (count == 4 ? 42 : half ? 56 : 96) && !sizes.aside
                                   && sizes.height == (count == 4 || !half ? 476 : 192 + 252) + rows, "\(sizes)")
                    }
                    print("\(name): lanes \(sizes.lane), strip \(sizes.strip), decks \(sizes.height), window at least \(DeckRoom.shared.least(sizes))")
                    let rep = rig.root.bitmapImageRepForCachingDisplay(in: rig.root.bounds)!
                    rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
                    try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(Int(width))x\(Int(height))-\(count)-\(shape.rawValue).png"))
                }
            }
        }
        lib.showDecks = false
        lib.choose("50")
        lib.opened = ["40", "41", "42", "43", "44", "45"]
        let browser = Rig(StudioHome(lib: lib), NSSize(width: 1280, height: 696))
        browser.settle(24)
        let shot = browser.root.bitmapImageRepForCachingDisplay(in: browser.root.bounds)!
        browser.root.cacheDisplay(in: browser.root.bounds, to: shot)
        try shot.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out + "-playlists.png"))
        let roomForTime = BrowserColumn.time.width(1280, fill: false) + 3
        home.check("a long set fits the usual time column", BrowserInk.release.width("2:12:05") <= roomForTime && BrowserInk.hours.width("23:59:59") <= roomForTime)
        DeckRoom.shared.height = .infinity
        let room = NSRect(x: 0, y: 70, width: 1280, height: 706)
        home.check("a window opens inside the free part of the screen", DeckRoom.placed(NSRect(x: 100, y: -40, width: 1480, height: 946), in: room) == room)
        home.check("one that fits stays where it is", DeckRoom.placed(NSRect(x: 20, y: 80, width: 1120, height: 690), in: room) == NSRect(x: 20, y: 80, width: 1120, height: 690))
        saved.removePersistentDomain(forName: domain)
        home.finish()
    }
}

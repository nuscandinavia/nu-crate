import AppKit
import SwiftUI
import StudioKit

private struct Picture: View {
    let menu: NSMenu
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(menu.items.enumerated()), id: \.offset) { _, item in
                if item.isSeparatorItem { Rectangle().fill(.white.opacity(0.14)).frame(height: 1).padding(.horizontal, 14).padding(.vertical, 5) } else {
                    HStack(spacing: 6) {
                        Text(item.state == .on ? "✓" : item.state == .mixed ? "–" : "").frame(width: 12)
                        Text(item.title).fontWeight(item.isSectionHeader ? .semibold : .regular).font(.system(size: item.isSectionHeader ? 11 : 13))
                        Spacer(minLength: 24)
                        if item.submenu != nil { Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).foregroundStyle(.white.opacity(0.6)) }
                    }.foregroundStyle(.white.opacity(item.isSectionHeader ? 0.5 : item.action != nil || item.submenu != nil ? 0.92 : 0.35)).padding(.horizontal, 8).padding(.vertical, 3)
                }
            }
        }.font(.system(size: 13)).padding(6).frame(minWidth: 220).fixedSize().background(RoundedRectangle(cornerRadius: 9).fill(Color(white: 0.17))).padding(12).background(.black)
    }
}

@main struct SongPlaces {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard, out = CommandLine.arguments.last!
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let lib = try Library()
        let times = TrackTimes([200.0, 400, 200, 300, 300, 280, 0]) { $0 }
        precondition(times.label(IndexSet(integer: 0)) == "28 min + 1 unknown")
        precondition(times.label(IndexSet(integersIn: 0..<6)) == "28 min")
        precondition(times.label(IndexSet([0, 2])) == "7 min")
        precondition(TrackTimes([3600.0, 60]) { $0 }.label([]) == "1 h 1 min")
        precondition(TrackTimes([Double.nan]) { $0 }.label([]) == "Time unknown")
        lib.choose("all")
        lib.inspector = true
        saved.set(false, forKey: "studio.match.open")
        let d = Stand(StudioHome(lib: lib), NSSize(width: 1500, height: 946))
        d.pump(1.5)
        func picture(_ items: [NSMenuItem], _ name: String) {
            let menu = NSMenu()
            items.forEach(menu.addItem)
            let view = NSHostingView(rootView: Picture(menu: menu)), rig = Rig(Picture(menu: menu), view.fittingSize)
            rig.settle(6)
            let rep = rig.root.bitmapImageRepForCachingDisplay(in: rig.root.bounds)!
            rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        }
        func flat(_ items: [NSMenuItem]) -> [NSMenuItem] { items.flatMap { [$0] + flat($0.submenu?.items ?? []) } }

        let lists = lib.lists.filter { $0.kind != 1 && $0.id != SongLists.hidden && !$0.name.allSatisfy(\.isWhitespace) }
        var counts = [String: Int]()
        for shelf in lists { for id in Set(shelf.ids) { counts[id, default: 0] += 1 } }
        let sample = lib.rows.enumerated().filter { $0.offset % 97 == 0 }.map(\.element)
        d.expect("every playlist of a song is found", sample.allSatisfy { SongLists.homes($0, lib).count == counts[$0] ?? 0 }, "\(sample.count) songs, \(lists.count) playlists")
        let made = lib.custom
        lib.custom = made + [Shelf(id: "speed", name: "Speed", parent: "root", order: 99, kind: 0, ids: [], unavailable: false)]
        var start = cpu()
        _ = SongLists.homes(sample[0], lib)
        let first = Double(cpu() - start) / 1e6
        lib.custom = made
        _ = SongLists.homes(sample[0], lib)
        start = cpu()
        for id in sample { _ = SongLists.homes(id, lib) }
        let each = Double(cpu() - start) / Double(sample.count) / 1e6
        d.expect("finding them is quick", each < 8 && first < 40, String(format: "%.1f ms after a change, then %.3f ms", first, each))

        let many = lib.rows.max { counts[$0] ?? 0 < counts[$1] ?? 0 }!
        lib.selected = many
        d.pump(0.5)
        let homes = SongLists.homes(many, lib)
        d.expect("a long row of playlists is folded", homes.count > 4 && d.find("Show \(homes.count - 3) more") != nil, "\(homes.count)")
        d.shot(out, "many")
        d.press("Show \(homes.count - 3) more")
        d.shot(out, "all")
        d.expect("and opens", d.find("Show \(homes.count - 3) more") == nil && lib.selected == many)

        let song = lib.rows.first { id in SongLists.homes(id, lib).filter { $0.shelf.kind == 0 && $0.shelf.parent != "root" }.count == 1 && (3...5).contains(counts[id] ?? 0) }!
        lib.selected = song
        d.pump(0.4)
        d.shot(out, "song")
        let home = SongLists.homes(song, lib).first { $0.shelf.kind == 0 && $0.shelf.parent != "root" }!, label = "Go to " + home.shelf.name + (home.folder.map { " in " + $0 } ?? "")
        lib.opened = []
        lib.choose(home.id); lib.query = "zzqx"; lib.applyQuery(); lib.choose("all"); lib.selected = song
        d.pump(0.4)
        d.press(label, wait: 0.6)
        d.expect("a click goes to the playlist with the song selected", lib.folder == home.id && lib.selected == song && lib.query.isEmpty, "\(lib.folder) \(lib.query)")
        d.expect("the folder in the sidebar is open", lib.opened.contains(home.shelf.parent))
        func rows(_ v: NSView) -> BrowserRows? { v as? BrowserRows ?? v.subviews.lazy.compactMap(rows).first }
        if let grid = rows(d.rig.root), let at = lib.entries.firstIndex(where: { $0.track == song }) {
            let row = CGRect(x: grid.visibleRect.minX, y: CGFloat(at) * CGFloat(RowSize.height), width: 10, height: CGFloat(RowSize.height))
            d.expect("the song is in view", grid.visibleRect.insetBy(dx: 0, dy: -1).contains(row), "\(row) \(grid.visibleRect)")
        }
        d.shot(out, "there")

        let menu = SongLists.menu([song], lib), all = flat(menu), plain = lib.lists.filter { $0.kind == 0 && !$0.unavailable && $0.id != SongLists.hidden && !$0.name.allSatisfy(\.isWhitespace) }
        let offered = all.filter { $0.submenu == nil && !$0.isSeparatorItem && $0.title != "New playlist…" }
        d.expect("the menu has every playlist you can add to", offered.count == plain.count, "\(offered.count) of \(plain.count)")
        d.expect("the ones that have it are ticked and off", all.filter { $0.state == .on }.count == SongLists.homes(song, lib).filter { $0.shelf.kind == 0 }.count && all.filter { $0.state == .on }.allSatisfy { $0.action == nil })
        d.expect("no empty folders", all.allSatisfy { $0.submenu?.items.isEmpty != true })
        d.expect("nothing recent yet", all.allSatisfy { !$0.isSectionHeader })
        picture(menu, "menu")
        if let folder = menu.first(where: { $0.submenu != nil })?.submenu { let inner = folder.items; inner.forEach(folder.removeItem); picture(inner, "folder") }

        let target = plain.first { !$0.ids.contains(song) && !$0.ids.isEmpty && $0.parent != "root" }!, before = lib.lists.first { $0.id == target.id }!.ids.count
        let pick = flat(SongLists.menu([song], lib)).first { $0.title == target.name && $0.action != nil }!
        _ = pick.target?.perform(pick.action)
        d.pump(0.4)
        d.expect("a pick adds the song", lib.lists.first { $0.id == target.id }?.ids.count == before + 1, target.name)
        d.expect("track info shows it at once", SongLists.homes(song, lib).contains { $0.id == target.id })
        let again = SongLists.menu([song], lib)
        d.expect("it is on top the next time", again.first?.title == "Recent" && again[1].title == target.name && again[1].state == .on)
        let other = lib.tracks.keys.first { !lib.lists.first { $0.id == target.id }!.ids.contains($0) }!
        let two = SongLists.menu([song, other], lib)
        d.expect("two songs, one of them there, shows a dash", two[1].state == .mixed && two[1].action != nil)
        picture(two, "recent")

        let room = FileManager.default.temporaryDirectory.appendingPathComponent("nu-places-\(ProcessInfo.processInfo.processIdentifier)")
        try FileManager.default.createDirectory(at: room, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: room) }
        let list = lib.lists.first { $0.id == home.id }!
        for end in ["m3u8", "csv", "txt"] {
            let file = room.appendingPathComponent("List." + end)
            var asked = ""
            SongLists.ask = { name, format in asked = format == end ? name : ""; return file }
            SongLists.save(list, lib, as: end)
            let text = (try? String(contentsOf: file, encoding: .utf8)) ?? "", lines = text.split(whereSeparator: \.isNewline)
            let songs = list.ids.compactMap { lib.tracks[$0] }
            let valid = end == "csv" ? text.hasPrefix("Position,Artist,Title,") && text.contains("\r\n1,") && lines.count >= songs.count + 1 :
                end == "txt" ? lines.count == songs.count : lines.filter { !$0.hasPrefix("#") }.map(String.init) == songs.map(\.path)
            d.expect("saved as \(end)", asked == list.shown && valid, "\(lines.count) lines")
        }
        SongLists.ask = { _, _ in room.appendingPathComponent("gone/List.txt") }
        SongLists.save(list, lib)
        d.expect("a failed save says so", lib.message.hasPrefix("The playlist could not be saved."), lib.message)
        lib.message = ""
        SongLists.ask = { _, _ in nil }
        SongLists.save(list, lib)
        d.expect("cancel says nothing", lib.message.isEmpty)
        d.expect("the menu bar item follows the list", SongLists.savable(lib))
        lib.choose("all")
        d.expect("and is off without one", !SongLists.savable(lib))
        print("failed", d.failed)
        exit(d.failed == 0 ? 0 : 1)
    }
}

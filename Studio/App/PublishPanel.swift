import SwiftUI
import StudioKit

private func playlistCount(_ n: Int) -> String { n == 1 ? "1 playlist" : "\(n.formatted()) playlists" }
func publishedAmounts(_ tracks: Int, _ lists: Int, _ tags: Int = 0, _ sets: Int = 0) -> String {
    [tracks > 0 ? trackCount(tracks) : nil, lists > 0 ? playlistCount(lists) : nil, tags > 0 ? tags == 1 ? "1 My Tag" : "\(tags.formatted()) My Tags" : nil,
     sets > 0 ? setCount(sets) : nil].compactMap { $0 }.formatted(.list(type: .and).locale(Locale(identifier: "en_US")))
}
private func setCount(_ n: Int) -> String { n == 1 ? "1 set" : "\(n.formatted()) sets" }

struct PublishBar: View {
    @ObservedObject var lib: Library
    @ObservedObject var publishing: Publishing
    let show: () -> Void

    private var line: String {
        if case .running(let step, _) = publishing.phase { return step }
        if publishing.cut { return publishing.halted == nil ? "The last publish was cut off." : "The last restore was cut off." }
        guard let plan = publishing.plan, !publishing.settling else { return "" }
        if plan.tracks.isEmpty, plan.lists.isEmpty, lib.leaving == 0, lib.cut.lists.isEmpty, lib.mytags.wait.isEmpty, publishing.idle { return publishing.pause.first ?? (plan.blocked.isEmpty ? "Rekordbox has all of this." : "Nothing to publish.") }
        return publishedAmounts(plan.tracks.count + lib.leaving + publishing.besides(plan), plan.lists.count + publishing.smart.count + publishing.shifted(lib).count, lib.mytags.wait.count, publishing.sets.sets.count) + " not in Rekordbox yet."
    }

    var body: some View {
        if RekordboxHome.there, !lib.history.isEmpty || !lib.custom.isEmpty || lib.smart.waiting > 0 || !lib.cut.isEmpty || !lib.added.isEmpty || !lib.added.lists.isEmpty || !lib.mytags.wait.isEmpty || !lib.past.unsent.isEmpty || publishing.last != nil || publishing.cut {
            VStack(spacing: 0) {
                Rule()
                HStack(spacing: 12) {
                    Text(line).foregroundStyle(Theme.secondary).monospacedDigit()
                    Spacer(minLength: 0)
                    Button(action: show) { Text("Publish to Rekordbox").fontWeight(.medium).outline() }.fixedSize()
                }.padding(.horizontal, 22).frame(height: 58)
            }
            .onAppear { publishing.enter(lib) }
            .onChange(of: [lib.history.count, lib.refresh.count, lib.smart.waiting, lib.past.unsent.count, Int(lib.added.turn)]) { publishing.compare(lib) }
        }
    }
}

struct PublishPanel: View {
    @ObservedObject var lib: Library
    @ObservedObject var publishing: Publishing
    let doubts: Set<String>
    let back: () -> Void
    @State private var asking = false
    @State var all = false
    @State private var every = false
    static let short = (tracks: 8, blocked: 4)

    private var plan: PublishPlan { publishing.plan ?? PublishPlan() }
    private var idle: Bool { !publishing.phase.busy && !publishing.settling && !publishing.cut }
    private var new: Bool { !publishing.added.songs.isEmpty && publishing.chosen(AddedStore.songsRow) }
    private var quiet: Set<String> { Set(plan.tracks.filter { $0.careful == nil && !doubts.contains($0.id) }.map(\.id)).intersection(publishing.added.songs) }
    private var rows: [PublishPlan.Track] {
        let out = quiet.union(publishing.skipped.compactMap(\.id))
        return out.isEmpty ? plan.tracks : plan.tracks.filter { !out.contains($0.id) }
    }
    private var skips: [Skip] {
        let run = publishing.skipped.map { Skip(song: $0.id ?? $0.set ?? "", set: $0.set != nil, groups: $0.groups ?? [], reason: $0.reason) }
        var seen = Set<String>()
        return (run + plan.blocked.map { Skip(song: $0.id, set: false, groups: $0.groups, reason: $0.reason) }).filter { seen.insert($0.id).inserted }
    }
    private var tracks: [PublishPlan.Track] {
        let out = new ? [] : Set(publishing.added.songs)
        return rows.filter { publishing.chosen($0, doubts) && !out.contains($0.id) }
    }
    private var lists: [PublishPlan.List] { plan.lists.filter { publishing.chosen($0) } }
    private var smart: [SmartChange] { publishing.smart.filter { publishing.chosen($0) } }
    private var gone: Int { publishing.chosen(Removals.songsRow) ? lib.leaving : 0 }
    private var art: [String] { publishing.chosen(CoverSend.row) ? publishing.covers.ids : [] }
    private var cut: Int { publishing.chosen(Removals.listsRow) ? publishing.shifted(lib).count : 0 }
    private var tags: Int { (publishing.chosen(MyTags.row) ? lib.mytags.wait.count : 0) + heard }
    private var heard: Int { publishing.chosen(MyTags.said) ? lib.mytags.heard.tags : 0 }
    private var settled: Bool { plan.tracks.isEmpty && plan.lists.isEmpty && lib.leaving == 0 && lib.cut.lists.isEmpty && lib.mytags.wait.isEmpty && publishing.idle }
    private var empty: Bool { settled && lib.mytags.heard.songs == 0 }
    private var sets: Int { publishing.chosen(SetSend.row) ? publishing.sets.sets.count : 0 }
    private var picked: [String] {
        let rows = [(gone > 0, Removals.songsRow), (cut > 0, Removals.listsRow), (!art.isEmpty, CoverSend.row), (tags > heard, MyTags.row), (heard > 0, MyTags.said), (sets > 0, SetSend.row), (new, AddedStore.songsRow)]
        return tracks.map(\.id) + lists.map(\.id) + smart.map(\.id) + rows.filter(\.0).map(\.1) + (new ? quiet : [])
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                SmallButton("chevron.left", "Back to Changes", action: back).keyboardShortcut(.cancelAction)
                Text("Publish to Rekordbox").font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
                Spacer(minLength: 12)
                if idle, !empty {
                    let ids = picked
                    Button { publishing.publish(lib, ids) } label: { Text("Publish").fontWeight(.medium).outline(!publishing.held && !ids.isEmpty) }
                        .disabled(publishing.held || ids.isEmpty).fixedSize()
                } else if publishing.cut, !publishing.phase.busy {
                    Button { if let name = publishing.halted { Task { await LibraryBackups.shared.restore(lib, name) } } else { asking = true } } label: { Text(publishing.halted == nil ? "Restore the backup" : "Finish the restore").fontWeight(.medium).outline(!publishing.held) }
                        .disabled(publishing.held).fixedSize()
                }
            }.padding(.leading, 12).padding(.trailing, 22).frame(height: 54)
            Rule()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    state
                    if !publishing.skipped.isEmpty, !publishing.phase.busy, !publishing.cut { blocked }
                    if idle {
                        if !plan.lists.isEmpty || !publishing.smart.isEmpty || !lib.cut.lists.isEmpty || !publishing.added.lists.isEmpty { playlists }
                        if !lib.mytags.wait.isEmpty || lib.mytags.heard.songs > 0 { mytags }
                        if !rows.isEmpty || lib.leaving > 0 || !publishing.covers.ids.isEmpty || !publishing.added.songs.isEmpty { songs }
                        if !publishing.sets.sets.isEmpty { played }
                        if publishing.skipped.isEmpty, !plan.blocked.isEmpty || !publishing.pause.isEmpty { blocked }
                    }
                }.padding(.top, 4).padding(.bottom, 18)
            }
            if !publishing.phase.busy, !publishing.settling, !publishing.cut, let last = publishing.last { previous(last) }
        }
        .onAppear { publishing.freshen(lib) }
        .onChange(of: [lib.history.count, lib.refresh.count, Int(lib.added.turn)]) { publishing.compare(lib) }
        .alert("Restore the backup?", isPresented: $asking) {
            Button("Cancel", role: .cancel) {}
            Button("Restore") { publishing.restore(lib) }
        } message: { Text("Rekordbox goes back to before the last publish. Your changes stay in NU CRATE.") }
    }

    private var told: (String, String?) {
        let wait = lib.units.contains(where: \.playing) ? "The list updates when the decks stop." : "Reading Rekordbox again"
        switch publishing.phase {
        case .running(let step, _): return (step, "Leave Rekordbox closed.")
        case .done(let tracks, let lists):
            let all = publishedAmounts(tracks, lists, publishing.tagged, publishing.played), out = Set(skips.map(\.song)).count.formatted()
            let none = publishing.skipped.isEmpty ? "Rekordbox already has all of this." : "Nothing published, \(out) skipped."
            return (all.isEmpty ? none : skips.isEmpty ? all + " published." : "\(all) published, \(out) skipped.", publishing.settling ? wait : publishing.open ? nil : "You can open Rekordbox again.")
        case .restored: return ("The backup is back.", publishing.settling ? wait : "Your changes are still here.")
        case .failed(let reason): return (reason, publishing.settling ? wait : nil)
        case .idle: if publishing.settling { return (wait, nil) }
        }
        if publishing.helper, publishing.cut || !empty && !(settled && heard == 0) { return ("A part of Rekordbox still runs in the background.", publishing.cut ? "Quit it, then restore the backup." : "Quit it, then publish. It comes back with Rekordbox.") }
        if publishing.halted != nil { return ("The last restore was cut off.", publishing.open ? "Quit Rekordbox first, then finish it." : "Finish it before you open Rekordbox.") }
        if publishing.cut { return ("The last publish was cut off.", publishing.open ? "Quit Rekordbox first, then restore the backup." : "Restore the backup before you open Rekordbox.") }
        if publishing.plan == nil { return ("", nil) }
        if empty { return (plan.blocked.isEmpty && publishing.pause.isEmpty ? "Rekordbox has all of this." : "Nothing to publish.", nil) }
        if settled, heard == 0 { return ("Rekordbox has all of this.", "You can add the tags found in comments too.") }
        if publishing.open { return ("Quit Rekordbox first, then publish.", nil) }
        let chosen = publishedAmounts(tracks.count + gone + Set(art).union(new ? publishing.added.songs : []).subtracting(tracks.map(\.id)).count, lists.count + smart.count + cut, tags, sets)
        return (chosen.isEmpty ? "Nothing is chosen." : chosen + " chosen.", "A backup is made first.")
    }

    private var state: some View {
        let (title, note) = told
        return VStack(alignment: .leading, spacing: 4) {
            Text(title).fontWeight(.medium).monospacedDigit()
            if let note { Text(note).font(.system(size: 13)).foregroundStyle(Theme.secondary) }
            if publishing.helper, title.hasPrefix("A part of Rekordbox") { Button { publishing.quitHelper() } label: { Text("Quit it").outline() }.fixedSize().padding(.top, 8) }
            if case .running(_, let part) = publishing.phase {
                UsbBar(part: part).padding(.top, 10).accessibilityHidden(false).accessibilityLabel("Progress").accessibilityValue(part.formatted(.percent.precision(.fractionLength(0))))
            }
        }.fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 22).padding(.top, 14).padding(.bottom, 6)
    }

    @ViewBuilder private var mytags: some View {
        ChangesTitle(text: "My Tags") {}
        if !lib.mytags.wait.isEmpty { row(MyTags.row, lib.mytags.wait.title, lib.mytags.wait.line) }
        if lib.mytags.heard.songs > 0 { row(MyTags.said, "Tags found in comments", lib.mytags.heard.line) }
    }

    @ViewBuilder private var songs: some View {
        ChangesTitle(text: "Tracks") {
            if rows.count > 1 {
                if !tracks.isEmpty { QuietButton("Leave all out") { publishing.leaveAll() } } else if publishing.moved { QuietButton("Put back") { publishing.putBack() } }
            }
        }
        if !publishing.added.songs.isEmpty {
            let n = publishing.added.songs.count
            row(AddedStore.songsRow, "\(n.formatted()) added \(n == 1 ? "track" : "tracks")", n == 1 ? "It joins the Rekordbox collection." : "They join the Rekordbox collection.")
        }
        if lib.leaving > 0 {
            let n = lib.leaving
            row(Removals.songsRow, "\(n.formatted()) removed \(n == 1 ? "track" : "tracks")", n == 1 ? "It leaves the Rekordbox collection." : "They leave the Rekordbox collection.")
        }
        if !publishing.covers.ids.isEmpty {
            let ids = publishing.covers.ids, first = ids.prefix(2).compactMap { lib.tracks[$0]?.title }.joined(separator: ", ")
            row(CoverSend.row, ids.count == 1 ? "1 changed cover" : "\(ids.count.formatted()) changed covers", first + (ids.count > 2 ? " and \((ids.count - 2).formatted()) more" : ""))
        }
        ForEach(all ? rows : Array(rows.prefix(Self.short.tracks))) { track in
            if let song = lib.tracks[track.id] {
                PublishRow(title: song.title, note: song.artist, line: line(track, song), warning: track.careful ?? (doubts.contains(track.id) ? "Still to check in Changes." : nil),
                           on: publishing.chosen(track, doubts)) { publishing.pick(track.id, $0) }
            }
        }
        ChangesMore(count: rows.count, short: Self.short.tracks, all: $all)
    }

    @ViewBuilder private var playlists: some View {
        ChangesTitle(text: "Playlists") {}
        if !lib.cut.lists.isEmpty || !publishing.added.lists.isEmpty {
            let n = lib.cut.lists.union(publishing.added.lists.map(\.id)).count, orders = lib.cut.orders.count
            let more = publishing.added.lists.reduce(0) { $0 + $1.now.count - $1.was.count }, less = lib.cut.spots.values.reduce(0) { $0 + $1.count }
            let parts = [(more, " added"), (less, " removed")].filter { $0.0 > 0 }.map { trackCount($0.0) + $0.1 } + (orders == 0 ? [] : [orders == 1 ? "1 new order" : "\(orders.formatted()) new orders"])
            row(Removals.listsRow, "\(n.formatted()) changed \(n == 1 ? "playlist" : "playlists")", parts.joined(separator: ", "))
        }
        ForEach(plan.lists) { list in
            PublishRow(title: list.name, note: "", line: line(list), warning: list.gone > 0 ? "Removes \(trackCount(list.gone)) from it in Rekordbox." : nil,
                       on: publishing.chosen(list)) { publishing.pick(list.id, $0) }
        }
        ForEach(publishing.smart) { list in
            if list.state == "both" {
                SmartChoice(change: list) { mine in
                    lib.smartChange(["do": "keep", "id": list.id, "mine": mine])
                    publishing.compare(lib)
                }
            } else {
                PublishRow(title: list.name, note: "", line: line(list), warning: nil, on: publishing.chosen(list)) { publishing.pick(list.id, $0) }
            }
        }
    }

    @ViewBuilder private var played: some View {
        let all = publishing.sets.sets, lost = all.reduce(0) { $0 + ($1.stick?.lines.count ?? 0) }
        ChangesTitle(text: "History") {}
        row(SetSend.row, "\(setCount(all.count)) from a USB", (all.prefix(2).map(\.title) + (all.count > 2 ? ["\((all.count - 2).formatted()) more"] : [])).joined(separator: ", ")
            + (lost > 0 ? " · \(trackCount(lost)) missing from Rekordbox" : ""))
    }

    @ViewBuilder private var blocked: some View {
        let skips = skips, ids = skips.map(\.song).filter { lib.tracks[$0] != nil }
        ChangesTitle(text: "Skipped") { if !ids.isEmpty { QuietButton(Set(ids).count == 1 ? "Select track" : "Select tracks") { lib.showTracks(Set(ids).sorted()) } } }
        ForEach(publishing.pause, id: \.self) { line in Text(line).foregroundStyle(Theme.secondary).monospacedDigit().padding(.horizontal, 22).padding(.vertical, 9) }
        ForEach(every ? skips : Array(skips.prefix(Self.short.blocked))) { item in
            ChangesRow(song: item.set ? nil : lib.tracks[item.song], title: item.set ? publishing.sets.sets.first { $0.stick?.mark == item.song }?.title ?? "Set" : "Track not in the library",
                       line: [item.set ? "History" : names(item.groups), item.reason].filter { !$0.isEmpty }.joined(separator: " · ")) {}
        }
        ChangesMore(count: skips.count, short: Self.short.blocked, all: $every)
    }

    private func row(_ id: String, _ title: String, _ line: String) -> some View {
        PublishRow(title: title, note: "", line: line, warning: nil, on: publishing.chosen(id)) { publishing.pick(id, $0) }
    }

    private func previous(_ last: Publishing.Last) -> some View {
        VStack(spacing: 0) {
            Rule()
            HStack(spacing: 12) {
                Text("Last publish " + Date(timeIntervalSince1970: last.date).formatted(.relative(presentation: .named)) + " · " + publishedAmounts(last.tracks, last.lists, last.tags ?? 0, last.sets ?? 0))
                    .foregroundStyle(Theme.secondary).monospacedDigit()
                Spacer(minLength: 0)
                Button { asking = true } label: { Text("Restore the backup").outline() }.disabled(publishing.held).fixedSize()
            }.padding(.horizontal, 22).frame(height: 58)
        }
    }

    private func names(_ groups: [String]) -> String {
        let labels = ["cues": "Cues", "genre": "Genre", "color": "Color", "title": "Title", "artist": "Artist", "key": "Key", "released": "Release date", "rating": "Rating", "comment": "Comments",
                      "added": "Added track", "cover": "Cover", "removed": "Removed track", "tags": "My Tags", "lists": "Playlists"]
        return groups.compactMap { labels[$0] ?? EditGroup(rawValue: $0)?.further }.joined(separator: ", ")
    }

    private func line(_ track: PublishPlan.Track, _ song: Song) -> String {
        guard let old = lib.original[track.id] else { return names(track.groups) }
        let found = CueDifference(old, PublishPlan.after(old, song, track.groups)), parts = found.layout + found.info
        return parts.isEmpty ? names(track.groups) : parts.joined(separator: " · ")
    }

    private func line(_ list: SmartChange) -> String {
        guard let mine = list.mine else { return "Intelligent, deleted" }
        guard let old = list.theirs else { return "Intelligent, new, \(trackCount(mine.tracks))" }
        var parts = [String]()
        if old.name != mine.name { parts.append("Name \(old.name) → \(mine.name)") }
        if old.folder != mine.folder { parts.append("Folder \(old.folder) → \(mine.folder)") } else if list.moved { parts.append("New place") }
        if old.lines != mine.lines || old.all != mine.all { parts.append("New rules, \(old.tracks.formatted()) → \(trackCount(mine.tracks))") }
        return (["Intelligent"] + parts).joined(separator: " · ")
    }

    private func line(_ list: PublishPlan.List) -> String {
        if list.kind == 1 { return "New folder" }
        guard let was = list.was else { return "New, \(trackCount(list.ids.count))" }
        var parts = [String]()
        if was.name != list.name { parts.append("Name \(was.name) → \(list.name)") }
        if was.ids != list.ids { parts.append(was.ids.count == list.ids.count ? "New order" : "\(trackCount(was.ids.count)) → \(list.ids.count.formatted())") }
        return parts.joined(separator: " · ")
    }
}

private struct Skip: Identifiable {
    let song: String, set: Bool, groups: [String], reason: String
    var id: String { ([song, reason] + groups).joined(separator: "\n") }
    init(song: String, set: Bool, groups: [String], reason: String) {
        (self.song, self.set, self.groups) = (song, set, groups)
        self.reason = reason.hasSuffix(".") && !reason.contains(". ") ? String(reason.dropLast()) : reason
    }
}

private struct PublishRow: View {
    let title, note, line: String
    let warning: String?
    let on: Bool
    let pick: (Bool) -> Void
    @State private var hover = false

    var body: some View {
        Button { pick(!on) } label: {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Image(systemName: on ? "checkmark.square.fill" : "square").font(.system(size: 14)).foregroundStyle(on ? Theme.ink : Theme.tertiary)
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(Text(title).fontWeight(.medium))   \(Text(note).foregroundStyle(Theme.tertiary))").lineLimit(1)
                    Text(line).font(.system(size: 13)).foregroundStyle(Theme.secondary).monospacedDigit().fixedSize(horizontal: false, vertical: true)
                    if let warning { Text(warning).font(.system(size: 13)).fixedSize(horizontal: false, vertical: true) }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.padding(.horizontal, 22).padding(.vertical, 9).background(hover ? Theme.hover : .clear).contentShape(Rectangle())
        }
        .onHover { hover = $0 }
        .accessibilityLabel(note.isEmpty ? title : "\(title), \(note)").accessibilityValue([on ? "Chosen" : "Left out", line, warning].compactMap { $0 }.joined(separator: ". "))
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

import SwiftUI
import StudioKit

@MainActor final class LibraryBackups: ObservableObject {
    struct Wrote: Decodable, Equatable { let tracks, lists, tags, sets: Int }
    struct Backup: Decodable, Equatable, Identifiable {
        let name, reason, state: String, at: Double, tracks, lists: Int?, wrote: Wrote?, current: Bool
        var id: String { name }
        var date: Date { Date(timeIntervalSince1970: at) }
        var ready: Bool { state == "ready" }
    }
    struct Day: Identifiable { let id: Date, rows: [Backup] }
    enum Result: Equatable { case back(Date, Int), failed(String) }
    private struct Event: Decodable { let event: String, list: [Backup]?, cloud, broken: Bool? }

    static let shared = LibraryBackups()
    @Published private(set) var all: [Backup]?
    @Published private(set) var cloud = false
    @Published private(set) var broken = false
    @Published private(set) var result: Result?
    private(set) var since: Date?
    private var reads = 0

    var rows: [Backup] { (all ?? []).filter(\.ready) }
    var days: [Day] {
        Dictionary(grouping: rows) { Calendar.current.startOfDay(for: $0.date) }.map { Day(id: $0.key, rows: $0.value) }.sorted { $0.id > $1.id }
    }
    var left: (part: Int, synced: Int, other: Int) {
        let rest = (all ?? []).filter { !$0.ready }, part = rest.count { ["thinned", "incomplete"].contains($0.state) }, synced = rest.count { $0.state == "synced" }
        return (part, synced, rest.count - part - synced)
    }

    func read(_ lib: Library) async {
        guard let tool = Publishing.shared.tool else { return all = [] }
        reads += 1
        let run = reads
        since = Turns.look(lib, Publishing.shared.last?.backup)
        var found: Event?
        try? await ReviewTool.lines(tool.program, ["backups"] + tool.places, nil) { line in
            if let event = try? JSONDecoder().decode(Event.self, from: line), event.event == "backups" { found = event }
        }
        guard run == reads else { return }
        (all, cloud, broken) = (found?.list ?? all ?? [], found?.cloud == true, found?.broken == true)
    }

    func restore(_ lib: Library, _ name: String) async {
        result = nil
        let date = all?.first { $0.name == name }?.date
        switch await Publishing.shared.goBack(lib, to: name) {
        case .success(let note): result = .back(note.map { Date(timeIntervalSince1970: $0.since) } ?? date ?? Date(), note?.lost ?? 0)
        case .failure(let why): result = why.reason.isEmpty ? nil : .failed(why.reason)
        }
        await read(lib)
    }

    func rest() { if !Publishing.shared.phase.busy, !Publishing.shared.settling { result = nil } }

    func words(_ item: Backup) -> String {
        let whole = since.map { $0 <= item.date } ?? true || Publishing.shared.last?.backup == item.name
        return "Restored: tracks, playlists, cues in Rekordbox\nReverted: everything done in Rekordbox since then\nBack in Changes: everything published since then"
            + (whole ? "" : "\nPossibly missing there: changes published before \(SettingsBackup.when(since ?? item.date))")
            + "\nBacked up first: current library\nNot affected: audio files"
    }
}

struct SettingsRekordboxBackups: View, SettingsPane {
    @ObservedObject var lib: Library
    @ObservedObject var backups = LibraryBackups.shared
    @Binding var open: Bool

    var body: some View {
        heading("Rekordbox backups").task { await backups.read(lib) }
        row(backups.all == nil ? "Reading backups" : backups.rows.first.map { "Last backup " + SettingsBackup.when($0.date) } ?? "No backup yet", spoken: true) {
            Button { open = true } label: { Text("Show backups").outline() }
        }.monospacedDigit()
        note("Full Rekordbox library · before every write from NU CRATE · no audio files").padding(.bottom, 4)
    }
}

struct LibraryBackupsPage: View {
    @ObservedObject var lib: Library
    @ObservedObject var backups = LibraryBackups.shared
    @ObservedObject var publishing = Publishing.shared
    let back: () -> Void
    @State private var chosen: LibraryBackups.Backup?

    private var ready: Bool { !publishing.phase.busy && !publishing.settling && !publishing.held && !publishing.cut && !backups.cloud }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                SmallButton("chevron.left", "Back to Files and backups", action: back).keyboardShortcut(.cancelAction)
                Text("Rekordbox backups").font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
                Spacer(minLength: 12)
                if let folder = publishing.tool?.backups, backups.all?.isEmpty == false {
                    Button { NSWorkspace.shared.open(folder) } label: { Text("Show in Finder").outline() }.fixedSize()
                }
            }.padding(.leading, 18).padding(.trailing, 28).frame(height: 58)
            Rule()
            state
            Rule()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(backups.days) { day in
                        Text(Self.day(day.id)).font(Theme.text(13, .medium)).foregroundStyle(Theme.secondary).padding(.top, 18).padding(.bottom, 4).accessibilityAddTraits(.isHeader)
                        ForEach(day.rows) { item in
                            BackupRow(item: item, ready: ready) { chosen = item }
                            if item.id != day.rows.last?.id { Rule() }
                        }
                    }
                    if let rest { Text(rest).font(Theme.text(13)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true).padding(.top, 20) }
                }.padding(.horizontal, 28).padding(.bottom, 24)
            }
        }
        .preference(key: CrateHandlesEscapeKey.self, value: true)
        .task { await backups.read(lib) }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in reread() }
        .onChange(of: publishing.last) { reread() }
        .onDisappear { backups.rest() }
        .alert(chosen.map { "Restore \(SettingsBackup.when($0.date))?" } ?? "", isPresented: Binding(get: { chosen != nil }, set: { if !$0 { chosen = nil } }), presenting: chosen) { item in
            Button("Cancel", role: .cancel) {}
            Button("Restore") { restore(item.name) }
        } message: { Text(backups.words($0)) }
    }

    private func reread() { if !publishing.phase.busy { Task { await backups.read(lib) } } }
    private func restore(_ name: String) { Task { await backups.restore(lib, name) } }

    static func day(_ date: Date, _ now: Date = Date()) -> String {
        let days = Calendar.current
        if days.isDate(date, inSameDayAs: now) { return "Today" }
        if let before = days.date(byAdding: .day, value: -1, to: now), days.isDate(date, inSameDayAs: before) { return "Yesterday" }
        let day = Date.FormatStyle.dateTime.month(.abbreviated).day()
        return date.formatted(days.isDate(date, equalTo: now, toGranularity: .year) ? day : day.year())
    }

    private var rest: String? {
        let (part, synced, other) = backups.left
        func many(_ n: Int, _ one: String, _ more: String) -> String? { n == 0 ? nil : n == 1 ? "1 more backup " + one : "\(n.formatted()) more backups " + more }
        let lines = [many(part, "incomplete, not restorable", "incomplete, not restorable"),
                     many(synced, "from Cloud Library Sync, not restorable", "from Cloud Library Sync, not restorable"),
                     many(other, "unreadable in this version of NU CRATE", "unreadable in this version of NU CRATE")].compactMap { $0 }
        return lines.isEmpty ? nil : lines.joined(separator: " · ")
    }

    private var told: (String, String?) {
        let quit = publishing.open ? "Quit Rekordbox, then " : ""
        if case .running(let step, _) = publishing.phase { return (step, "Keep Rekordbox closed") }
        if publishing.halted != nil { return ("Last restore interrupted", quit.isEmpty ? "Finish before opening Rekordbox" : quit + "finish") }
        if publishing.cut { return ("Last publish interrupted", quit.isEmpty ? "Restore its backup before opening Rekordbox" : quit + "restore its backup") }
        switch backups.result {
        case .back(let date, let lost):
            let wait = lib.units.contains(where: \.playing) ? "Reread when the decks stop" : "Reading Rekordbox again"
            let missing = lost == 0 ? "Previous state saved in this list" : "\(trackCount(lost)) possibly with a newer waveform or beatgrid · analyze again in Rekordbox"
            return ("Rekordbox restored · \(SettingsBackup.when(date))", publishing.settling ? wait : missing)
        case .failed(let reason): return (reason, publishing.settling ? "Reading Rekordbox again" : nil)
        case nil: break
        }
        if backups.all?.isEmpty == true { return ("No backup yet", "Created before every write to Rekordbox") }
        if publishing.open { return ("Rekordbox is open", "Quit it to restore a backup") }
        if publishing.helper { return ("Rekordbox background process active", "Quit it to restore a backup") }
        if backups.cloud { return ("Cloud Library Sync is on", "Overrides any restore · switch it off in Rekordbox first") }
        if backups.broken { return ("Rekordbox library unreadable", "Replaceable with a backup from this list") }
        return ("Full Rekordbox library, before every write from NU CRATE", "Restore time: a few seconds")
    }

    private var state: some View {
        let (title, note) = told
        return HStack(alignment: .center, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).fontWeight(.medium).monospacedDigit()
                if let note { Text(note).font(Theme.text(13)).foregroundStyle(Theme.secondary) }
                if case .running(_, let part) = publishing.phase {
                    UsbBar(part: part).padding(.top, 8).accessibilityHidden(false).accessibilityLabel("Progress").accessibilityValue(part.formatted(.percent.precision(.fractionLength(0))))
                }
            }.fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            if !publishing.phase.busy {
                if let name = publishing.halted { Button { restore(name) } label: { Text("Finish the restore").outline() }.disabled(publishing.held).fixedSize() }
                else if publishing.cut { Button { publishing.restore(lib) } label: { Text("Restore the backup").outline() }.disabled(publishing.held).fixedSize() }
                else if publishing.helper, !publishing.open { Button { publishing.quitHelper() } label: { Text("Quit it").outline() }.fixedSize() }
            }
        }.padding(.horizontal, 28).padding(.vertical, 14).frame(minHeight: 80)
    }
}

private struct BackupRow: View {
    let item: LibraryBackups.Backup, ready: Bool, restore: () -> Void
    @State private var hover = false

    private var time: String { item.date.formatted(date: .omitted, time: .shortened) }
    private var wrote: String { item.wrote.map { publishedAmounts($0.tracks, $0.lists, $0.tags, $0.sets) } ?? "" }

    var body: some View {
        HStack(spacing: 14) {
            HStack(spacing: 14) {
                Text(time).foregroundStyle(Theme.secondary).frame(width: 66, alignment: .leading)
                Text(item.reason).layoutPriority(1)
                Text(wrote).foregroundStyle(Theme.tertiary)
                Spacer(minLength: 0)
                Text(trackCount(item.tracks ?? 0)).foregroundStyle(Theme.secondary).fixedSize()
            }.monospacedDigit().lineLimit(1).accessibilityElement(children: .combine)
            Group {
                if item.current { Text("Current").foregroundStyle(Theme.tertiary).padding(.trailing, 14) } else {
                    Button(action: restore) {
                        Text("Restore").padding(.horizontal, 14).frame(height: 28).foregroundStyle(hover && ready ? Theme.ink : Theme.secondary)
                            .background(Capsule(style: .circular).fill(hover && ready ? StudioInk.hover : .clear)).contentShape(Capsule())
                    }.onHover { hover = $0 }.disabled(!ready).opacity(ready ? 1 : 0.4).accessibilityLabel("Restore the backup from \(SettingsBackup.when(item.date))")
                }
            }.frame(width: 84, alignment: .trailing)
        }.frame(height: 36)
    }
}

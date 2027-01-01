import SwiftUI
import StudioKit

struct SettingsData: View, SettingsPane {
    @ObservedObject var lib: Library
    @ObservedObject var daily = DailyBackup.shared
    @Binding var backups: Bool
    @State private var read: Date?
    @State private var chosen: Date?

    var body: some View {
        heading("Overview").onAppear(perform: look)
        DataMap(tracks: lib.catalog.tracks.count, playlists: lib.custom.count, changes: lib.history.count,
                newer: daily.last.map { day in lib.history.count { $0.date > day } } ?? lib.history.count, read: read, last: daily.last).padding(.bottom, 4)
        divider()
        if let files = lib.files {
            SettingsFiles(lib: lib, tags: files)
            divider()
        }
        heading("NU CRATE backup")
        row(daily.last.map { "Last backup " + SettingsBackup.when($0) } ?? "No backup yet", spoken: true) {
            if daily.last != nil {
                restore
                Button { show(all.first?.url) } label: { Text("Show in Finder").outline() }
            }
            Button { withAnimation(SceneMotion.change) { daily.save(lib.data) } } label: { Text("Back up now").outline() }
        }.monospacedDigit()
        Group {
            if daily.issue.isEmpty { note("Daily · changes, playlists, settings · no audio files") }
            else { Text(daily.issue).font(Theme.text(13)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true) }
        }.padding(.bottom, 4)
        if Publishing.shared.tool != nil, RekordboxHome.there {
            divider()
            SettingsRekordboxBackups(lib: lib, open: $backups)
            divider()
        }
        row("Data folder", spoken: true) { Button { show(lib.data) } label: { Text("Show in Finder").outline() } }
    }

    static let warning = "Restored: changes, playlists, settings\nBacked up first: current state\nNot affected: Rekordbox, audio files\nNU CRATE restarts"
    private var all: [(date: Date, url: URL)] { SettingsBackup(folder: lib.data).all }
    private var restore: some View {
        Menu {
            ForEach(all.prefix(24), id: \.date) { item in Button(SettingsBackup.when(item.date).sentence) { chosen = item.date } }
        } label: { Text("Restore…").outline() }.menuStyle(.button).menuIndicator(.hidden).fixedSize()
            .alert(chosen.map { "Restore \(SettingsBackup.when($0))?" } ?? "", isPresented: Binding(get: { chosen != nil }, set: { if !$0 { chosen = nil } }), presenting: chosen) { date in
                Button("Cancel", role: .cancel) {}
                Button("Restore") { daily.restore(SettingsBackup.stamp.string(from: date), in: lib) }
            } message: { _ in Text(Self.warning) }
    }

    private func look() {
        daily.look(lib.data)
        read = try? lib.data.appendingPathComponent("catalog.json").resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
    }
    private func show(_ url: URL?) { if let url { NSWorkspace.shared.activateFileViewerSelecting([url]) } }
}

private extension String {
    var sentence: String { prefix(1).uppercased() + dropFirst() }
}

struct DataMap: View {
    let tracks, playlists, changes, newer: Int
    let read, last: Date?

    private func when(_ date: Date?) -> String? { date?.formatted(.dateTime.month(.abbreviated).day().hour().minute()) }
    private func many(_ count: Int, _ one: String) -> String { "\(count.formatted()) \(one)\(count == 1 ? "" : "s")" }
    private var safe: Bool { last != nil && newer == 0 }

    var body: some View {
        HStack(spacing: 0) {
            node("Rekordbox", tracks.formatted(), tracks == 1 ? "track" : "tracks", when(read).map { "Read \($0)" } ?? (RekordboxHome.there ? "Not read yet" : "Not on this Mac"), true)
            link(true)
            node("NU CRATE", changes.formatted(), changes == 1 ? "change" : "changes", many(playlists, "playlist") + " made here", true)
            link(safe)
            node("Backup", last?.formatted(.dateTime.month(.abbreviated).day()) ?? "None", last?.formatted(date: .omitted, time: .shortened) ?? "",
                 last == nil ? "" : newer == 0 ? "No newer track edits" : "\(many(newer, "track edit")) since", safe)
        }.frame(height: 116)
    }

    private func node(_ title: String, _ large: String, _ unit: String, _ line: String, _ on: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).foregroundStyle(Theme.secondary)
            Spacer(minLength: 0)
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(large).font(.system(size: 24, weight: .medium).monospacedDigit()).foregroundStyle(Theme.ink)
                Text(unit).foregroundStyle(Theme.secondary)
            }
            Text(line).lineLimit(1, reservesSpace: true).foregroundStyle(on ? Theme.tertiary : Theme.ink).padding(.top, 4)
        }.font(Theme.text(13)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.85).padding(14)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(Theme.faint))
            .accessibilityElement(children: .combine)
    }
    private func link(_ on: Bool) -> some View {
        Path { p in
            p.move(to: CGPoint(x: 5, y: 5)); p.addLine(to: CGPoint(x: 23, y: 5))
            if on { p.move(to: CGPoint(x: 18, y: 0.5)); p.addLine(to: CGPoint(x: 23, y: 5)); p.addLine(to: CGPoint(x: 18, y: 9.5)) }
        }.stroke(on ? Theme.secondary : Theme.tertiary, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round, dash: on ? [] : [2, 5]))
            .frame(width: 28, height: 10).accessibilityHidden(true)
    }
}

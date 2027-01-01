import SwiftUI
import StudioKit

struct HistoryActions: View {
    let lib: Library
    let set: PlayedSet

    var body: some View {
        if set.fresh { Button("Import") { lib.past.sticks.bring([set]) } }
        if set.tracks.isEmpty, let tape = set.tapes.first {
            TapeActions(lib: lib, set: set, tape: tape)
        } else {
            Button("Create playlist…") { lib.playlist(from: set) }
            Button("Add to Tag List") { lib.addTags(set.songs) }
            if let tape = set.tapes.first(where: { $0.id == lib.past.tape.reel?.id }) {
                Button("Copy recording tracklist") { lib.copyTracklist(set, recording: tape) }
                    .disabled(!tape.starts.contains { $0 != nil })
                Button("Copy full set tracklist") { lib.copyTracklist(set, fullSet: true) }
            } else { Button("Copy tracklist") { lib.copyTracklist(set) } }
            if set.own || set.stick != nil && !set.fresh { Button("Rename") { lib.past.renaming = set.id } }
            if !set.fresh { Button("Add a recording…") { lib.past.ask("Choose the recording of this set.", Recorder.folder) { lib.past.add($0, to: set) } } }
        }
        if set.sendable { Button("Publish to Rekordbox" + (set.skipped.map { " (\($0))" } ?? "")) { lib.past.send.send(set) } }
        if set.removable { Button("Remove from History") { lib.past.sticks.remove(set) } }
    }
}

struct HistoryMore: View {
    let lib: Library
    let set: PlayedSet

    var body: some View {
        Menu { HistoryActions(lib: lib, set: set) } label: {
            Image(systemName: "ellipsis").font(.system(size: 15, weight: .medium)).foregroundStyle(Theme.tertiary).frame(width: 34, height: 34).contentShape(Rectangle())
        }.menuStyle(.button).menuIndicator(.hidden).fixedSize().help("History actions").accessibilityLabel("Actions for \(set.title)")
    }
}

struct HistoryName: View {
    @ObservedObject var past: PlayHistory
    let set: PlayedSet
    let font: Font

    var body: some View {
        if past.renaming == set.id {
            NameInput(text: set.name, prompt: set.title, size: 13.5) { text in
                if let text { past.rename(set, text) } else { past.renaming = nil }
            }
            .padding(.horizontal, 13).frame(width: 260, height: 34).studioFieldBorder(true)
        } else {
            Text(set.title).font(font).lineLimit(1)
        }
    }
}

struct HistoryHeading: View {
    let lib: Library
    let set: PlayedSet

    private var facts: [[String]] {
        let count = trackCount(set.tracks.count), there = (set.stick.map { ["from " + $0.name] } ?? []) + ((set.own || set.stick != nil) && set.sent == 1 ? ["In Rekordbox"] : [])
        return (there.isEmpty ? [] : [[count, set.when, set.long] + there, [count, set.when] + there, [count] + there]) + [[count, set.when, set.long], [count, set.long], [count], []]
    }

    var body: some View {
        HistoryName(past: lib.past, set: set, font: Theme.brand(18)).minimumScaleFactor(0.8).layoutPriority(1)
        ViewThatFits(in: .horizontal) {
            ForEach(facts, id: \.self) {
                Text($0.joined(separator: "  ·  ")).fixedSize()
            }
        }.font(.system(size: 13).monospacedDigit()).foregroundStyle(Theme.tertiary)
        HistoryMore(lib: lib, set: set).layoutPriority(1)
        if set.fresh { BringButton(past: lib.past, set: set).layoutPriority(1) } else { SendButton(send: lib.past.send, set: set).layoutPriority(0.5) }
    }
}

struct HistoryPage: View {
    let lib: Library
    @ObservedObject var past: PlayHistory
    let query: String
    @State private var width = 1000.0

    private struct Month: Identifiable {
        let id: Date
        var sets: [PlayedSet]
    }

    private func months(_ sets: [PlayedSet]) -> [Month] {
        var all = [Month]()
        for set in sets {
            let start = Calendar.current.dateInterval(of: .month, for: set.date)?.start ?? set.date
            if all.last?.id == start { all[all.count - 1].sets.append(set) } else { all.append(Month(id: start, sets: [set])) }
        }
        return all
    }

    var body: some View {
        let found = past.found(query), months = months(found.filter { !$0.fresh })
        if found.isEmpty, past.sticks.unread.isEmpty {
            Text(!past.ready ? "" : query.isEmpty ? "No sets yet" : "No set matches").foregroundStyle(Theme.tertiary).frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    StickSets(lib: lib, past: past, sticks: past.sticks, found: found.filter(\.fresh), width: width)
                    ForEach(months) { month in
                        Text(month.id.formatted(.dateTime.month(.wide).year())).font(Theme.brand(16)).padding(.top, 22).padding(.bottom, 8).padding(.leading, 12)
                            .accessibilityAddTraits(.isHeader)
                        ForEach(month.sets) { HistoryRow(lib: lib, past: past, set: $0, width: width) }
                    }
                }.padding(.horizontal, 7).padding(.bottom, 22)
            }.onGeometryChange(for: Double.self) { Double(Int($0.size.width) / 10 * 10) } action: { width = $0 }
        }
    }
}

struct HistoryRow: View {
    let lib: Library
    @ObservedObject var past: PlayHistory
    let set: PlayedSet
    let width: Double
    @State private var hover = false

    var body: some View {
        HStack(spacing: 14) {
            HistoryName(past: past, set: set, font: .system(size: 13.5, weight: .medium)).foregroundStyle(Theme.ink)
            Spacer(minLength: 8)
            Group {
                if !set.fresh, width >= 640 + past.column { Text(set.source).frame(width: past.column, alignment: .leading) }
                Text(set.brief).frame(width: 104, alignment: .trailing)
                Text(set.more > 0 ? "\(set.more.formatted()) more" : trackCount(set.tracks.count)).frame(width: 74, alignment: .trailing)
                if width >= 630 { Text(set.long).frame(width: 118, alignment: .trailing) }
            }.foregroundStyle(Theme.tertiary).lineLimit(1)
            HistoryMore(lib: lib, set: set)
        }.font(.system(size: 13).monospacedDigit()).padding(.leading, 12).padding(.trailing, 4).frame(height: 38)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(hover ? Theme.hover : .clear))
            .contentShape(Rectangle()).onHover { hover = $0 }
            .onTapGesture { lib.choose(set.folder) }
            .contextMenu {
                Button("Open") { lib.choose(set.folder) }
                Divider()
                HistoryActions(lib: lib, set: set)
            }
            .accessibilityElement(children: .contain).accessibilityLabel(set.title).accessibilityAddTraits(.isButton).accessibilityAction { lib.choose(set.folder) }
    }
}

import StudioKit
import SwiftUI

struct FilterBar: View {
    @ObservedObject var lib: Library
    @ObservedObject var quick: QuickBar
    @AppStorage(CueKernel.notation) private var camelot = true
    @AppStorage(QuickBar.rangeKey) private var range = 6

    var body: some View {
        if quick.open {
            GeometryReader { area in row(area.size.width) }.frame(height: FilterShape.height)
                .onChange(of: range) { quick.follow() }
            Rule()
        }
    }

    private func row(_ width: CGFloat) -> some View {
        let wide = width >= 780, side: CGFloat = width < 580 ? 11 : 19
        return HStack(spacing: 0) {
            FilterCanvas(quick: quick, camelot: camelot)
                .frame(maxWidth: FilterShape(3000).width, maxHeight: .infinity).layoutPriority(1)
            if wide { GenreFilter(quick: quick) }
            Spacer(minLength: 0)
            HStack(spacing: wide ? 8 : 2) {
                FitButton(quick: quick, words: wide)
                FilterPill(label: "More filters", lit: !lib.filtered.isEmpty) { FilterMenu(lib: lib, genres: !wide) } face: { Image(systemName: "ellipsis").font(.system(size: 13, weight: .medium)) }
            }
        }.padding(.leading, side).padding(.trailing, side)
    }
}

private struct FilterPill<Items: View, Face: View>: View {
    let label: String
    let lit: Bool
    @ViewBuilder let items: Items
    @ViewBuilder let face: Face
    @State private var hover = false

    var body: some View {
        Menu { items } label: {
            face.foregroundStyle(lit || hover ? Theme.ink : Theme.secondary).frame(minWidth: 28, minHeight: 28)
                .background(Capsule(style: .circular).fill(hover ? StudioInk.hover : .clear))
                .overlay(Capsule(style: .circular).strokeBorder(lit ? Theme.ink : .clear, lineWidth: 1.5))
                .contentShape([.interaction, .focusEffect], Capsule(style: .circular))
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().onHover { hover = $0 }.accessibilityLabel(label).help(label)
    }
}

private struct FitButton: View {
    @ObservedObject var quick: QuickBar
    let words: Bool
    @State private var hover = false

    var body: some View {
        let on = quick.fitted, ready = on || quick.deck != nil
        Button { quick.toggleFit() } label: {
            HStack(spacing: 7) {
                MatchMark(active: on, height: 11.5)
                if words { Text("Fits deck").font(.system(size: 12.5, weight: .medium)).fixedSize() }
            }.padding(.horizontal, words ? 12 : 5).frame(height: 30)
                .foregroundStyle(on || hover && ready ? Theme.ink : Theme.secondary)
                .background(Capsule(style: .circular).fill(hover && ready ? StudioInk.hover : .clear))
                .overlay(Capsule(style: .circular).strokeBorder(on ? Theme.ink : words ? StudioInk.edge : .clear, lineWidth: on ? 1.5 : 1))
                .contentShape([.interaction, .focusEffect], Capsule(style: .circular)).opacity(ready ? 1 : 0.4)
        }.disabled(!ready).onHover { hover = $0 }
            .accessibilityLabel("Fits deck").accessibilityAddTraits(on ? .isSelected : [])
            .help(ready ? "BPM and keys that fit the master deck" : "No track on the master deck")
    }
}

private struct GenreFilter: View {
    @ObservedObject var quick: QuickBar

    var body: some View {
        let words = quick.words(.genre, quick.now)
        HStack(spacing: 0) {
            FilterPill(label: "Genre filter", lit: words != nil) { GenreItems(quick: quick) } face: {
                HStack(spacing: 6) {
                    Text(words ?? "Genre").font(.system(size: 12.5, weight: .medium)).lineLimit(1).fixedSize()
                    Image(systemName: "chevron.down").font(.system(size: 9.5, weight: .medium)).foregroundStyle(Theme.tertiary)
                }.padding(.horizontal, 11)
            }
            if words != nil { ClearMark(label: "Clear genre filter") { quick.clear(.genre) } }
        }
    }
}

private struct ClearMark: View {
    let label: String
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark").font(.system(size: 8.5, weight: .semibold)).foregroundStyle(hover ? Theme.ink : Theme.tertiary)
                .frame(width: 24, height: 34).contentShape(Rectangle())
        }.onHover { hover = $0 }.accessibilityLabel(label)
    }
}

private struct GenreItems: View {
    @ObservedObject var quick: QuickBar

    var body: some View {
        let chosen = quick.now.genres
        let all = quick.genres.enumerated().map { ($0.element, quick.counts.of(.genre, $0.offset)) }.filter { $0.1 > 0 || chosen.contains($0.0) }.sorted { $0.0 < $1.0 }
        if !chosen.isEmpty {
            Button("Clear") { quick.clear(.genre) }
            Divider()
        }
        ForEach(all, id: \.0) { name, count in
            let title = (name.isEmpty ? "No genre" : name) + "  (\(count.formatted()))"
            Button { quick.toggle(name) } label: { if chosen.contains(name) { Label(title, systemImage: "checkmark") } else { Text(title) } }
        }
    }
}

struct FilterMenu: View {
    @ObservedObject var lib: Library
    var genres = true

    var body: some View {
        ForEach(["All", "Played", "Unplayed"], id: \.self, content: play)
        Divider()
        ForEach(PlayHistory.filters, id: \.self, content: play)
        if genres, lib.quick.open {
            Divider()
            Menu("Genre") { GenreItems(quick: lib.quick) }
        }
        TagFilterMenu(lib: lib)
        Divider()
        Button("Show session (\(lib.played.count))") { lib.choose("session") }
        Divider()
        if !lib.sifted, let last = lib.quick.last {
            Button("Last filter: " + lib.quick.words(last, []).joined(separator: " · ")) { lib.quick.recall() }
        }
        Button("Save as intelligent playlist…") { lib.smartFromFilter() }.disabled(!lib.quick.now.on && lib.tagFilter.isEmpty)
        Button("Save as playlist…") { lib.playlistFromFilter() }.disabled(!lib.sifted || lib.rows.isEmpty)
    }

    private func play(_ name: String) -> some View {
        Button { lib.playFilter = name } label: { if lib.playFilter == name { Label(name, systemImage: "checkmark") } else { Text(name) } }
    }
}

struct FilterButton: View {
    @ObservedObject var lib: Library
    @ObservedObject var quick: QuickBar
    @State private var hover: Int?

    var body: some View {
        let words = lib.sieve, title = quick.open ? "Hide filter bar  ⇧⌘E" : "Show filter bar  ⇧⌘E"
        Group {
            if words.isEmpty {
                SmallButton("line.3.horizontal.decrease", title, on: quick.open) { quick.open.toggle() }
            } else {
                HStack(spacing: 0) {
                    Button { quick.open.toggle() } label: {
                        HStack(spacing: 7) {
                            Image(systemName: "line.3.horizontal.decrease")
                            if !quick.open {
                                ViewThatFits(in: .horizontal) {
                                    Text(words.joined(separator: " · ")).fixedSize()
                                    Text(words.count == 1 ? "1 filter" : "\(words.count) filters").fixedSize()
                                    Text("\(words.count)").fixedSize()
                                }.monospacedDigit()
                            }
                        }.foregroundStyle(Theme.ink).padding(.leading, 13).padding(.trailing, 5).frame(height: 34).contentShape(Rectangle())
                    }.onHover { hover = $0 ? 0 : nil }.accessibilityLabel(title).accessibilityValue(words.joined(separator: ", ")).help(title)
                    Button { quick.clear() } label: {
                        Image(systemName: "xmark").font(.system(size: 10, weight: .semibold)).foregroundStyle(hover == 1 ? Theme.ink : Theme.secondary)
                            .padding(.leading, 5).padding(.trailing, 13).frame(height: 34).contentShape(Rectangle())
                    }.onHover { hover = $0 ? 1 : nil }.accessibilityLabel("Clear all filters").help("Clear all filters")
                }.font(.system(size: 13, weight: .medium))
                    .background(Capsule(style: .circular).fill(hover == nil ? .clear : StudioInk.hover))
                    .overlay(Capsule(style: .circular).strokeBorder(Theme.ink, lineWidth: 1.5).allowsHitTesting(false))
            }
        }.contextMenu { FilterMenu(lib: lib) }
    }
}

struct TrackTimes {
    private var ends: [(time: Double, unknown: Int)] = [(0, 0)]

    init() {}
    init<Row>(_ rows: [Row], duration: (Row) -> Double?) {
        ends.reserveCapacity(rows.count + 1)
        var total = 0.0, unknown = 0
        for row in rows {
            if let length = duration(row), length.isFinite, length > 0 { total += length }
            else { unknown += 1 }
            ends.append((total, unknown))
        }
    }

    func label(_ selection: IndexSet) -> String? {
        guard ends.count > 1 else { return nil }
        var seconds = 0.0, unknown = 0
        if selection.count > 1 {
            for range in selection.rangeView {
                guard range.upperBound < ends.count else { return nil }
                let a = ends[range.lowerBound], b = ends[range.upperBound]
                seconds += b.time - a.time
                unknown += b.unknown - a.unknown
            }
        } else if let all = ends.last { (seconds, unknown) = all }
        guard seconds > 0, let minutes = Int(exactly: (seconds / 60).rounded()) else { return "Time unknown" }
        let time = minutes == 0 ? "<1 min" : minutes < 60 ? "\(minutes) min" :
            minutes % 60 == 0 ? "\(minutes / 60) h" : "\(minutes / 60) h \(minutes % 60) min"
        return unknown > 0 ? "\(time) + \(unknown.formatted()) unknown" : time
    }
}

struct FilterCount: View {
    @ObservedObject var lib: Library
    @ObservedObject var selection: BrowserSelection
    @ObservedObject var quick: QuickBar
    @ObservedObject var glance: QuickGlance

    @ObservedObject var covers: CoverOrder
    init(_ lib: Library) { (self.lib, selection, quick, glance, covers) = (lib, lib.selection, lib.quick, lib.quick.glance, lib.coverOrder) }

    private var texts: [String] {
        if let percent = covers.percent { return ["Sorting covers · \(percent)%", "\(percent)%"] }
        if let shown = glance.shown { return ["\(shown.words) · \(trackCount(shown.count))", trackCount(shown.count), shown.count.formatted()] }
        let selected = selection.rows.count > 1
        let count = (selected ? selection.rows.count : lib.rows.count).formatted()
        let title = selected ? "\(count) selected" : quick.active ? "\(count) of \(trackCount(quick.counts.rows))" : trackCount(lib.rows.count)
        let short = selected ? "\(count) selected" : quick.active ? "\(count) of \(quick.counts.rows.formatted())" : count
        guard let time = lib.trackTimes.label(selection.rows) else { return [title, count] }
        return ["\(title) · \(time)", "\(count) · \(time)", short, count]
    }

    var body: some View {
        if glance.shown != nil || quick.active || selection.rows.count > 1 || !lib.past.owns(lib.folder) { count }
    }
    private var count: some View {
        let options = texts
        return ViewThatFits(in: .horizontal) {
            ForEach(options.indices, id: \.self) { Text(options[$0]).fixedSize() }
        }.font(.system(size: 13).monospacedDigit()).foregroundStyle(glance.shown == nil ? Theme.tertiary : Theme.ink)
            .help(options[0]).accessibilityLabel(options[0])
    }
}

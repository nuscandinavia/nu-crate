import SwiftUI
import StudioKit

@_silgen_name("nu_studio_difference")
private func studioDifference(_ input: UnsafePointer<UInt8>, _ count: Int, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int

struct CueDifference: Decodable {
    private(set) var layout = [String](), info = [String]()

    private struct Side: Encodable {
        let bpm, first: Double
        let hot: [String: Double], memory: [Double], pinkHot: [String], pinkMemory: [Double], cueColors: CueColors, cueLoops: CueLoops, info: [String: String]
        init(_ song: Song) {
            (bpm, first, hot, memory, pinkHot, pinkMemory) = (song.bpm, song.first, song.hot, song.memory, song.pinkHot, song.pinkMemory)
            cueColors = song.cueColors ?? CueColors()
            cueLoops = song.loops
            var info: [String: String] = ["Key": CueKernel.camelot(song.key) ?? song.key, "Genre": song.genre,
                    "Rating": song.rating == 0 ? "" : "\(song.rating)", "Color": song.color == 0 ? "" : TrackPalette.names[song.color],
                    "Release date": song.released, "Title": song.title, "Artist": song.artist, "Comments": song.comment ?? "",
                    "Analysis note": song.analysisNote ?? "", "Cover": song.artOverride ?? ""]
                .merging(song.furtherInfo) { a, _ in a }
            self.info = info
        }
    }

    init(_ before: Song, _ after: Song) {
        guard let input = try? JSONEncoder().encode(["before": Side(before), "after": Side(after)]) else { return }
        var result = [UInt8](repeating: 0, count: 16384)
        let length = input.withUnsafeBytes { studioDifference($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &result, result.count) }
        if length > 0, let found = try? JSONDecoder().decode(CueDifference.self, from: Data(result.prefix(length))) { self = found }
    }
}

struct ChangeGroup: Identifiable, Equatable {
    let id: Int
    var first: Int
    var several = false
    var day = false

    static func list(_ history: [Revision]) -> [ChangeGroup] {
        var out = [ChangeGroup]()
        let calendar = Calendar.current
        var day: DateInterval?
        for i in history.indices.reversed() {
            let date = history[i].date, id = history[i].original.id
            if let last = out.last, day?.contains(date) == true {
                let next = history[last.first].date, same = history[last.first].original.id == id
                if date == next, !same || last.several {
                    if last.id == last.first || last.several {
                        out[out.count - 1].several = true
                        out[out.count - 1].first = i
                        continue
                    }
                } else if same, !last.several, next.timeIntervalSince(date) < 600 {
                    out[out.count - 1].first = i
                    continue
                }
            }
            let fresh = day?.contains(date) != true
            if fresh { day = calendar.dateInterval(of: .day, for: date) }
            out.append(ChangeGroup(id: i, first: i, day: fresh))
        }
        return out
    }
}

struct ChangesPanel: View {
    @ObservedObject var lib: Library
    @ObservedObject var timing: StudioTiming
    @ObservedObject var reviews = EditReviews.shared
    @ObservedObject private var queue = ReviewQueue.shared
    @State var state = AnalysisState.now
    @State private var groups = [ChangeGroup]()
    @State private var newest = Set<Int>()
    @State private var asking = false
    @State private var replacing = false
    @State var all = false
    @State private var every = false
    @ObservedObject var publishing = Publishing.shared
    @State var publish = false
    static let short = (cues: 5, edits: 8)

    private var footnote: String {
        return timing.issue ?? ""
    }

    private var undecided: [AnalysisResult] { state.results.filter { !reviews.decides($0) } }

    private var lost: CueLoss? { undecided.compactMap(\.lost).filter { $0.words != nil }.reduce(nil) { a, b in a.map { $0 + b } ?? b } }
    private func use(_ fits: (AnalysisResult) -> Bool) { Analyses.shared.use(undecided.filter(fits).map(\.id), in: lib) }

    private var height: CGFloat { min(600, (NSScreen.main?.visibleFrame.height ?? 890) - 200) }

    var body: some View {
        Group {
            if publish { PublishPanel(lib: lib, publishing: publishing, doubts: Set(open.map(\.id))) { publish = false } } else { list }
        }
            .frame(width: 600, height: height)
            .background { escape }
            .preference(key: CrateHandlesEscapeKey.self, value: reviews.open != nil || publish)
            .onChange(of: lib.history.count, initial: true) { regroup() }
            .followsAnalysis($state)
            .task { await reviews.refresh() }
            .onDisappear { reviews.open = nil }
            .alert("Discard new cues for \(trackCount(undecided.count))?", isPresented: $asking) {
                Button("Cancel", role: .cancel) {}
                Button("Discard all", role: .destructive) { Analyses.shared.discard(undecided.map(\.id)) }
            } message: { Text("The tracks keep the cues they have now.") }
            .alert("Replace \(lost?.things ?? "")?", isPresented: $replacing) {
                Button("Cancel", role: .cancel) {}
                if undecided.contains(where: { $0.lost?.words == nil }) { Button("Use the others") { use { $0.lost?.words == nil } } }
                Button("Replace all", role: .destructive) { use { _ in true } }
            } message: { Text("They are on \(trackCount(undecided.filter { $0.lost?.words != nil }.count)). ⌘Z brings them back.") }
    }

    private func regroup() {
        var seen = Set<String>(), latest = Set<Int>()
        groups = ChangeGroup.list(lib.history)
        for group in groups where !group.several && seen.insert(lib.history[group.id].original.id).inserted { latest.insert(group.id) }
        newest = latest
    }

    @ViewBuilder private var escape: some View {
        if reviews.open != nil {
            Button("Close details") { reviews.open = nil }.keyboardShortcut(.cancelAction).opacity(0).accessibilityHidden(true)
        }
    }

    private var open: [EditReviewReport.Track] { reviews.doubts(queue).filter { lib.tracks[$0.id]?.uuid == $0.uuid } }

    private var list: some View {
        let doubts = open
        return VStack(spacing: 0) {
            ReviewBar(lib: lib, reviews: reviews, need: undecided.count + state.failed.count + doubts.count)
            Rule()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    running
                    if !state.results.isEmpty { cues }
                    if !doubts.isEmpty || !state.failed.isEmpty { open(doubts) }
                    if !groups.isEmpty { edits }
                }.padding(.top, 4).padding(.bottom, 18)
            }
            PublishBar(lib: lib, publishing: publishing) {
                reviews.open = nil
                publish = true
            }
        }
    }

    private func checked(fresh: Bool) -> [String: EditReviewReport.Track] {
        return [:]
    }

    @ViewBuilder private var cues: some View {
        let known = checked(fresh: true)
        ChangesTitle(text: "New cues") {
            if undecided.count > 1 {
                QuietButton("Discard all") { asking = true }
                Button { if lost == nil { use { _ in true } } else { replacing = true } } label: { Text("Use all").fontWeight(.medium).outline() }
            }
        }
        ForEach(every ? state.results : Array(state.results.prefix(Self.short.cues))) { result in
            NewCueRow(lib: lib, reviews: reviews, result: result, track: known[result.id])
        }
        ChangesMore(count: state.results.count, short: Self.short.cues, all: $every)
    }

    @ViewBuilder private func open(_ doubts: [EditReviewReport.Track]) -> some View {
        ChangesTitle(text: "To check") {}
        ForEach(doubts) { DoubtRow(lib: lib, reviews: reviews, queue: queue, track: $0) }
        ForEach(state.failed.keys.sorted(), id: \.self) { id in
            if let song = lib.tracks[id] {
                ChangesRow(song: song, line: state.failed[id] ?? "") {
                    Button { Analyses.shared.start([id], in: lib) } label: { Text("Retry").outline() }
                    SmallButton("xmark", "Dismiss") { Analyses.shared.discard([id]) }
                }
            }
        }
    }

    @ViewBuilder private var edits: some View {
        let known = checked(fresh: false)
        ForEach(all ? groups : Array(groups.prefix(Self.short.edits))) { group in
            let id = newest.contains(group.id) ? lib.history[group.id].original.id : ""
            if group.day { ChangeDay(date: lib.history[group.id].date) }
            ChangeRow(lib: lib, reviews: reviews, group: group, track: known[id], tempo: timing.reviews[id])
        }
        ChangesMore(count: groups.count, short: Self.short.edits, all: $all)
        if !footnote.isEmpty {
            Text(footnote).font(.system(size: 12.5)).monospacedDigit().foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 22).padding(.top, 14)
        }
    }

    @ViewBuilder private var running: some View {
        if state.running, let song = lib.tracks[state.current ?? ""] {
            ChangesRow(song: song, line: state.total > 1 ? "Analyzing, \(state.place)" : "Analyzing") {
                Text(state.percent).font(.system(size: 13)).monospacedDigit().foregroundStyle(Theme.secondary).padding(.trailing, 2)
                AnalysisRing(value: state.progress)
                Button { Analyses.shared.cancel() } label: { Text("Cancel").outline() }.padding(.leading, 6).accessibilityLabel("Cancel analysis")
            }
        }
        if let issue = state.issue {
            HStack(spacing: 8) {
                Text(issue).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                SmallButton("xmark", "Dismiss") { Analyses.shared.discard([]) }
            }.padding(.horizontal, 22).padding(.vertical, 9)
        }
    }
}

struct ChangesTitle<Actions: View>: View {
    let text: String
    @ViewBuilder let actions: Actions

    var body: some View {
        HStack(spacing: 8) {
            Text(text).font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 12)
            actions
        }.frame(minHeight: 34).padding(.horizontal, 22).padding(.top, 14).padding(.bottom, 2)
    }
}

struct QuietButton: View {
    let title: String, action: () -> Void
    init(_ title: String, action: @escaping () -> Void) { (self.title, self.action) = (title, action) }
    var body: some View {
        Button(action: action) {
            Text(title).foregroundStyle(Theme.secondary).padding(.horizontal, 10).frame(height: 34).contentShape(Rectangle())
        }.fixedSize()
    }
}

struct ChangesRow<Trailing: View>: View {
    var song: Song?
    var title = "", note = ""
    let line: String
    var open: Bool?
    var toggle: () -> Void = {}
    @ViewBuilder let trailing: Trailing
    @State private var hover = false

    private var heading: (String, String) { song.map { ($0.title, $0.artist) } ?? (title, note) }

    var body: some View {
        let (title, note) = heading
        HStack(spacing: 8) {
            Button(action: toggle) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(Text(title).fontWeight(.medium))   \(Text(note).foregroundStyle(Theme.tertiary))").lineLimit(1)
                    Text(line).font(.system(size: 13)).foregroundStyle(Theme.secondary).monospacedDigit().lineLimit(open == false ? 2 : nil)
                        .fixedSize(horizontal: false, vertical: true)
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .allowsHitTesting(open != nil)
            .accessibilityLabel("\(title), \(note)").accessibilityValue(line)
            .accessibilityHint(open == nil ? "" : open == true ? "Hides the details" : "Shows the details")
            trailing
        }
        .padding(.horizontal, 22).padding(.vertical, 9)
        .background(hover && open != nil ? Theme.hover : .clear)
        .contentShape(Rectangle())
        .onTapGesture { if open != nil { toggle() } }
        .onHover { hover = $0 }
    }
}

struct ChangesMore: View {
    let count, short: Int
    @Binding var all: Bool

    var body: some View {
        if count > short {
            Button { all.toggle() } label: {
                Text(all ? "Show fewer" : "Show all \(count.formatted())").font(.system(size: 13)).monospacedDigit().foregroundStyle(Theme.secondary)
                    .padding(.horizontal, 22).frame(maxWidth: .infinity, minHeight: 40, alignment: .leading).contentShape(Rectangle())
            }
        }
    }
}

private struct ChangeDay: View {
    let date: Date
    private static let format: DateFormatter = {
        let format = DateFormatter()
        format.dateStyle = .medium
        format.doesRelativeDateFormatting = true
        return format
    }()
    var body: some View {
        ChangesTitle(text: Self.format.string(from: date)) {}
    }
}

private struct ChangeRow: View {
    @ObservedObject var lib: Library
    @ObservedObject var reviews: EditReviews
    let group: ChangeGroup
    let track: EditReviewReport.Track?
    let tempo: TempoReviews.Entry?

    private var history: [Revision] { lib.history }
    private var key: String { "edit:\(group.id)" }
    private var line: String {
        let edits = group.id - group.first + 1, last = history[group.id].name
        if group.several { return last }
        let same = !history[group.first...group.id].contains { $0.name != last }
        let name = edits == 1 ? last : same ? "\(last) ×\(edits)" : "\(edits) edits"
        let found = CueDifference(history[group.first].original, history[group.id].proposed)
        if found.layout.isEmpty, found.info.isEmpty { return name + " · No change" }
        let named = !found.layout.isEmpty && last != "Change BPM" || last == "Undo" || edits > 1
        return ((named ? [name] : []) + found.layout + found.info).joined(separator: " · ")
    }
    private var heading: (String, String) {
        guard group.several else { return (history[group.id].proposed.title, history[group.id].proposed.artist) }
        return (trackCount(group.id - group.first + 1), history[group.first...group.id].prefix(3).map(\.proposed.title).joined(separator: ", "))
    }

    var body: some View {
        let (title, note) = heading, told = track?.local != nil || tempo != nil, open = reviews.open == key
        VStack(alignment: .leading, spacing: 0) {
            ChangesRow(title: title, note: note, line: line, open: told ? open : nil, toggle: { reviews.open = open ? nil : key }) {
                VerdictMark(track: track, asking: reviews.asking, quiet: true)
                Text(history[group.id].date.formatted(date: .omitted, time: .shortened)).font(.system(size: 12.5)).monospacedDigit().foregroundStyle(Theme.tertiary)
            }
            if open, told { ReviewDetails(lib: lib, id: history[group.id].original.id, track: track, tempo: tempo) }
        }
    }
}

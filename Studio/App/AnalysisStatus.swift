import SwiftUI
import StudioKit

struct AnalysisState {
    var current: String?
    var progress = 0.0
    var finished = 0, total = 0
    var waiting = [String]()
    var results = [AnalysisResult]()
    var failed = [String: String]()
    var issue: String?
    var busy = false
    var running: Bool { current != nil || !waiting.isEmpty }
    var empty: Bool { !running && results.isEmpty && failed.isEmpty && issue == nil }
    var place: String { "\(min(finished + 1, total).formatted()) of \(total.formatted())" }
    var percent: String { min(1, max(0, progress)).formatted(.percent.precision(.fractionLength(0)).rounded(rule: .down)) }
    var spoken: String { (total > 1 ? place + ". " : "") + percent }

    @MainActor static var now: AnalysisState { of(.shared) }
    @MainActor static func of(_ work: Analyses) -> AnalysisState {
        let scans = AddedScans.shared
        if !work.running, scans.running {
            return .init(current: scans.current, progress: scans.progress, finished: scans.finished, total: scans.total, waiting: scans.waiting,
                         results: work.open, failed: work.failed, issue: work.issue, busy: false)
        }
        var state = AnalysisState(current: work.current, progress: work.progress, finished: work.finished, total: work.total,
                     waiting: work.waiting.filter(work.shows), results: work.open, failed: work.failed, issue: work.issue ?? work.resting, busy: work.running)
        if !state.running { work.keys.place(&state) }
        return state
    }
}

extension View {
    func followsAnalysis(_ state: Binding<AnalysisState>) -> some View {
        onReceive(Analyses.shared.objectWillChange.receive(on: RunLoop.main)) { _ in state.wrappedValue = .now }
    }
}

struct AnalysisStatus: View {
    @ObservedObject var lib: Library
    @ObservedObject private var queue = ReviewQueue.shared
    @ObservedObject private var reviews = EditReviews.shared
    @State var state = AnalysisState.now

    private var need: Int { state.results.filter { !reviews.decides($0) }.count + state.failed.count + reviews.doubts(queue).count }
    private var label: String { need > 0 ? "\(need.formatted()) to check" : "Changes" }
    private var spoken: String { need > 0 ? "\(trackCount(need)) to check" : reviews.started == nil ? "Nothing to check" : "Checking" }
    private var stamp: [Int] { [lib.history.count, state.results.count, queue.items.count, lib.refresh.count, state.busy ? 1 : 0] }

    var body: some View {
        Group {
            if state.running {
                ViewThatFits(in: .horizontal) {
                    bar(title: true, place: true)
                    bar(place: true)
                    bar()
                    bar(words: false)
                }
            } else { bar() }
        }
        .followsAnalysis($state)
        .task(id: stamp + [reviews.started == nil ? 0 : 1]) { await reviews.follow(stamp, in: lib) }
        .task { await SecondPass.shared.follow(lib) }
        .onChange(of: state.issue) { if let issue = state.issue, !state.running, lib.panel != .edits { lib.message = issue } }
    }

    private func bar(title: Bool = false, place: Bool = false, words: Bool = true) -> some View {
        HStack(spacing: 12) {
            if state.running { run(title, place) }
            if !lib.history.isEmpty || !lib.added.isEmpty || !lib.added.lists.isEmpty || !queue.items.isEmpty || !state.empty {
                Button { lib.panel = .edits } label: {
                    Group {
                        if words { Label(label, systemImage: "clock.arrow.circlepath") } else { Image(systemName: "clock.arrow.circlepath") }
                    }.monospacedDigit().fixedSize().outline(need > 0)
                }.accessibilityLabel("Changes").accessibilityValue(spoken)
            }
        }
    }

    private func run(_ title: Bool, _ place: Bool) -> some View {
        HStack(spacing: 0) {
            Button { lib.panel = .edits } label: {
                HStack(spacing: 9) {
                    AnalysisRing(value: state.progress)
                    if title, let song = lib.tracks[state.current ?? ""] {
                        Text(song.title).lineLimit(1).truncationMode(.tail).frame(maxWidth: 132, alignment: .leading)
                    }
                    Group {
                        Text(state.percent)
                        if place, state.total > 1 { Text(state.place).foregroundStyle(Theme.tertiary) }
                    }.monospacedDigit().fixedSize().layoutPriority(1)
                }.font(.system(size: 13)).padding(.leading, 12).padding(.trailing, 4).frame(height: 32).contentShape(Rectangle())
            }
            .help(state.issue ?? "").accessibilityLabel("Analyzing " + (lib.tracks[state.current ?? ""]?.title ?? ""))
            .accessibilityValue([state.spoken, state.issue].compactMap { $0 }.joined(separator: ". "))
            Button { Analyses.shared.running ? Analyses.shared.cancel() : AddedScans.shared.cancel() } label: {
                Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.secondary)
                    .frame(width: 30, height: 32).contentShape(Rectangle())
            }.help("Cancel analysis").accessibilityLabel("Cancel analysis")
        }.overlay(Capsule(style: .circular).strokeBorder(Color(white: 0.26)).allowsHitTesting(false))
    }
}

struct AnalysisRing: View {
    let value: Double
    var body: some View {
        ZStack {
            Circle().stroke(Theme.faint, lineWidth: 2)
            Circle().trim(from: 0, to: min(1, max(0.03, value))).stroke(Theme.ink, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }.frame(width: 14, height: 14).accessibilityHidden(true)
    }
}

struct AnalysisNow: View {
    let title: String
    let state: AnalysisState

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Text(title).fontWeight(.medium).lineLimit(1)
                if state.total > 1 { Text(state.place).foregroundStyle(Theme.tertiary).fixedSize() }
                Spacer(minLength: 0)
                Text(state.percent).fontWeight(.medium).fixedSize()
            }.font(Theme.text(13)).monospacedDigit()
            UsbBar(part: state.progress)
            if let issue = state.issue { Text(issue).font(Theme.text(13)).foregroundStyle(Theme.secondary) }
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .ignore).accessibilityLabel("Analyzing " + title)
        .accessibilityValue([state.spoken, state.issue].compactMap { $0 }.joined(separator: ". "))
    }
}

struct NewCueRow: View {
    @ObservedObject var lib: Library
    @ObservedObject var reviews: EditReviews
    let result: AnalysisResult
    let track: EditReviewReport.Track?

    private var key: String { "cue:" + result.id }

    var body: some View {
        let parts = CueDifference(result.original, result.proposed).layout, open = reviews.open == key
        let same = parts.isEmpty ? "Same grid and cues as now" : parts.joined(separator: " · ")
        let doubt = track.flatMap { $0.needsEyes || $0.verdict == .unsure ? $0.sentence : nil } ?? result.notes.first
        let own = result.original.authored, lost = result.lost?.words, line = open ? same : lost ?? doubt ?? same
        VStack(alignment: .leading, spacing: 0) {
            ChangesRow(song: result.proposed, line: line, open: open, toggle: { reviews.open = open ? nil : key }) {
                VerdictMark(track: track, asking: reviews.asking)
                if reviews.decides(result) {
                    Text(result.ready == true ? "Used when the deck stops" : "Codex decides").font(.system(size: 13)).foregroundStyle(Theme.tertiary).fixedSize()
                } else {
                    QuietButton(parts.isEmpty ? "Dismiss" : own ? "Keep" : "Discard") { Analyses.shared.discard([result.id]) }
                    if !parts.isEmpty { Button { Analyses.shared.use([result.id], in: lib) } label: { Text(own ? "Replace" : "Use").fontWeight(.medium).outline() }
                        .accessibilityHint(lost.map { $0 + "." } ?? "") }
                }
            }
            if open {
                VStack(alignment: .leading, spacing: 10) {
                    strip("Now", result.original)
                    strip("New", result.proposed)
                    ForEach(details, id: \.self) { Text($0).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true) }
                }.font(.system(size: 13)).padding(.horizontal, 22).padding(.vertical, 6)
                ReviewDetails(lib: lib, id: result.id, track: track, tempo: nil)
            }
        }
    }

    private var details: [String] {
        var all = [String]()
        if let lost = result.lost, let words = lost.words { all.append(words + (lost.names + lost.loops == 1 ? ". ⌘Z brings it back." : ". ⌘Z brings them back.")) }
        if result.original.beyond > 0 { all.append("Hot cues I–P stay.") }
        return all + (result.why ?? []) + result.notes
    }

    private func strip(_ name: String, _ song: Song) -> some View {
        HStack(spacing: 8) {
            Text(name).foregroundStyle(Theme.tertiary).frame(width: 40, alignment: .leading)
            CueStrip(song: song)
        }.accessibilityElement(children: .ignore).accessibilityLabel(name)
            .accessibilityValue(song.cueWords)
    }
}

private struct CueStrip: View {
    let song: Song
    @State private var image: CGImage?
    private static let width: CGFloat = 508
    private var key: StripRequest { StripRequest(song, width: Self.width) }

    var body: some View {
        ZStack {
            if let image = image ?? BrowserStrips.cached(key) { Image(decorative: image, scale: 2) }
        }
        .frame(width: Self.width, height: 32)
        .task(id: key) { image = await BrowserStrips.load(key, raw: song.rawCues) }
    }
}

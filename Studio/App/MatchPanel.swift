import SwiftUI
import StudioKit

struct MatchMark: View {
    var active = true
    var height = 13.0
    private struct Rings: Shape {
        var lens = false
        func path(in rect: CGRect) -> Path {
            let side = rect.height
            let left = Path(ellipseIn: CGRect(x: rect.minX, y: rect.minY, width: side, height: side))
            let right = Path(ellipseIn: CGRect(x: rect.maxX - side, y: rect.minY, width: side, height: side))
            if lens { return left.intersection(right) }
            var both = left
            both.addPath(right)
            return both
        }
    }
    var body: some View {
        ZStack {
            Rings().stroke(lineWidth: 1.5)
            if active { Rings(lens: true).fill() }
        }.padding(0.75).frame(width: height * 1.6, height: height).accessibilityHidden(true)
    }
}

struct MatchPanel: View {
    let lib: Library
    @StateObject private var model: MatchModel
    @ObservedObject private var focus = MatchFocus.shared
    @State private var deck = 0

    init(lib: Library) {
        self.lib = lib
        _model = StateObject(wrappedValue: MatchModel(lib))
    }

    var body: some View {
        Group {
            if let reference = model.result.reference {
                VStack(spacing: 0) {
                    MatchReference(reference: reference, energy: model.result.energy,
                                   decks: lib.visible.filter(\.loaded).map { ($0.number, $0.title) }, deck: Binding {
                        focus.track == nil ? deck : reference.deck > 0 ? reference.deck : -1
                    } set: {
                        focus.track = nil
                        deck = $0
                        model.follow($0)
                    })
                    Rule()
                    MatchList(lib: lib, model: model, result: model.result, target: model.target(from: reference.deck)).id(reference.id)
                }
            } else if model.ready {
                MatchNotice(title: "No deck loaded", text: "Load a track to see what mixes with it.")
            } else {
                Color.clear
            }
        }
        .onAppear { model.follow(deck) }
        .onDisappear {
            focus.track = nil
            model.close()
        }
    }
}

struct MatchList: View {
    let lib: Library
    let model: MatchModel
    let result: MatchModel.Result
    let target: Int
    @State private var picked: String?
    @State private var first = 0
    @State private var height = 900.0
    private static let row = 46.0, title = 28.0, step = 4, spare = 6

    private struct Offset: PreferenceKey {
        static let defaultValue: Double? = nil
        static func reduce(value: inout Double?, nextValue: () -> Double?) { value = nextValue() ?? value }
    }

    private var window: Range<Int> {
        let count = result.rows.count, start = max(0, min(first - Self.spare, count))
        return start..<min(count, first + Int(height / Self.row) + Self.step + Self.spare)
    }

    private var titles: [Int] { result.known == 0 ? [] : [0, result.known].filter { $0 < result.rows.count } }

    private func space(_ rows: Range<Int>) -> Double {
        Double(rows.count) * Self.row + Double(titles.count(where: rows.contains)) * Self.title
    }

    var body: some View {
        let shown = window, titles = titles
        ScrollView {
            VStack(spacing: 0) {
                Color.clear.frame(height: space(0..<shown.lowerBound))
                ForEach(shown, id: \.self) { n in
                    if titles.contains(n) { part(n == 0 ? "From your sets" : "More matches") }
                    row(result.rows[n], paired: n < result.known).frame(height: Self.row)
                }
                Color.clear.frame(height: space(shown.upperBound..<result.rows.count))
            }
            .padding(.vertical, 5)
            .background(GeometryReader { area in Color.clear.preference(key: Offset.self, value: -area.frame(in: .named("matches")).minY) })
            .background(DeckTrackMenu.Target(menu: menu))
        }
        .coordinateSpace(name: "matches")
        .background(GeometryReader { area in Color.clear.onChange(of: area.size.height, initial: true) { height = area.size.height } })
        .onPreferenceChange(Offset.self) { top in
            guard let top else { return }
            MainActor.assumeIsolated {
                model.scrolled(to: top)
                let start = max(0, Int(top / Self.row) / Self.step * Self.step)
                if start != first { first = start }
            }
        }
        .onContinuousHover { phase in
            if case .active = phase { model.hovers(true) } else { model.hovers(false) }
        }
        .accessibilityLabel("Matching tracks")
    }

    static func hit(_ top: Double, titles: [Int]) -> Int? {
        var y = top - 5
        guard y >= 0 else { return nil }
        for title in titles where y >= Double(title) * Self.row {
            y -= Self.title
            guard y >= Double(title) * Self.row else { return nil }
        }
        return Int((y / Self.row).rounded(.down))
    }

    private func menu(_ point: NSPoint) -> NSMenu? {
        guard let n = Self.hit(point.y, titles: titles), result.rows.indices.contains(n), let id = result.id(result.rows[n]), let song = lib.tracks[id] else { return nil }
        return TrackMenu(lib: lib, song: song, ids: [id], select: { pick(id) }).build()
    }

    private func pick(_ id: String) {
        picked = id
        if lib.rows.contains(id) { lib.selected = id }
    }

    private func part(_ title: String) -> some View {
        Text(title).font(Theme.text(12)).foregroundStyle(Theme.tertiary)
            .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).frame(height: Self.title).accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private func row(_ match: TrackMatch, paired: Bool) -> some View {
        if let id = result.id(match), let song = lib.tracks[id] {
            MatchRow(song: song, match: match, paired: paired, bpm: result.reference?.bpm ?? 0, target: target, picked: picked == id) { pick(id) } load: {
                lib.load(id, to: model.target(from: model.result.reference?.deck ?? 0))
            }
            .equatable().id(id)
        }
    }
}

private struct MatchNotice: View {
    let title, text: String
    var body: some View {
        VStack(spacing: 7) {
            MatchMark(active: false, height: 24).foregroundStyle(Theme.tertiary).padding(.bottom, 6)
            Text(title).font(Theme.brand(15))
            Text(text).foregroundStyle(Theme.secondary).multilineTextAlignment(.center)
        }.padding(.horizontal, 24).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct MatchEnergy: View {
    let energy: Int?
    let height: CGFloat
    static func words(_ energy: Int) -> String { "Energy \((Double(energy) / 20).formatted(.number.precision(.fractionLength(0)))) of 10" }
    var body: some View {
        Capsule().fill(Color(white: 0.17)).frame(width: 3, height: height)
            .overlay(alignment: .bottom) {
                if let energy { Capsule().fill(Color(white: 0.52)).frame(width: 3, height: max(3, height * Double(energy) / 200)) }
            }
            .opacity(energy == nil ? 0 : 1).accessibilityHidden(true)
    }
}

private struct MatchReference: View {
    let reference: MatchModel.Reference
    let energy: Int?
    let decks: [(number: Int, title: String)]
    @Binding var deck: Int

    private var caption: String { reference.deck == 0 ? "Not on a deck" : (deck == 0 && reference.master ? "Master · " : "") + "Deck \(reference.deck)" }

    var body: some View {
        HStack(spacing: 11) {
            HStack(spacing: 5) {
                MatchCover(path: reference.path, artwork: reference.artwork, override: reference.artOverride, side: 44)
                MatchEnergy(energy: energy, height: 44)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(reference.title).font(Theme.text(14, .semibold))
                Text(reference.artist).foregroundStyle(Theme.secondary)
            }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .trailing, spacing: 3) {
                HStack(spacing: 8) {
                    Text(reference.key.isEmpty ? "–" : CueKernel.label(reference.key))
                    Text(reference.bpm > 0 ? reference.bpm.formatted(.number.precision(.fractionLength(0...2))) : "–")
                }.font(Theme.text(13.5, .semibold).monospacedDigit())
                Menu {
                    choice("Follow the master deck", 0)
                    Divider()
                    ForEach(decks, id: \.number) { item in choice("Deck \(item.number) · \(item.title)", item.number) }
                } label: {
                    HStack(spacing: 4) {
                        Text(caption)
                        Image(systemName: "chevron.down").font(Theme.text(9, .semibold))
                    }.font(Theme.text(12)).foregroundStyle(Theme.tertiary).contentShape(Rectangle())
                }
                .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain)
                .help("Match another deck").accessibilityLabel("Match to").accessibilityValue(caption)
            }.fixedSize()
        }
        .padding(.horizontal, 14).padding(.vertical, 11)
    }

    private func choice(_ title: String, _ value: Int) -> some View {
        Button { deck = value } label: { if deck == value { Label(title, systemImage: "checkmark") } else { Text(title) } }
    }
}

private struct MatchCover: View {
    let path: String
    let artwork, override: String?
    let side: CGFloat
    @State private var art: CGImage?
    @State private var shown: [String]?
    @State private var turn = 0
    private var key: [String] { [path, artwork ?? "", override ?? ""] }

    var body: some View {
        Group {
            if let art = art ?? TrackArt.cached(path, artwork, width: 72, override: override) {
                Image(decorative: art, scale: 2).resizable().scaledToFill()
            } else { Image(systemName: "music.note").foregroundStyle(Theme.tertiary) }
        }
        .frame(width: side, height: side).background(Theme.fill)
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        .accessibilityHidden(true)
        .onReceive(StudioCovers.changed) { if $0.contains(path) { turn += 1 } }
        .task(id: key + ["\(turn)"]) {
            if shown != key { art = nil }
            shown = key
            let loaded = await TrackArt.load(path, artwork, width: 72, override: override)
            if !Task.isCancelled { art = loaded }
        }
    }
}

private struct MatchRow: View, Equatable {
    @AppStorage(CueKernel.notation) private var camelot = true
    let song: Song
    let match: TrackMatch
    let paired: Bool
    let bpm: Double
    let target: Int
    let picked: Bool
    let select, load: () -> Void
    @State private var hover = false

    static func == (a: Self, b: Self) -> Bool {
        a.match == b.match && a.paired == b.paired && a.picked == b.picked && a.target == b.target && a.bpm == b.bpm && a.song == b.song
    }

    private var steps: String { match.steps > 0 ? "+\(match.steps)" : "−\(abs(match.steps))" }
    private var relation: String {
        let turn = match.shift == 0 ? "" : (match.shift > 0 ? "♯" : "♭") + "\(abs(match.shift)) "
        switch match.relation {
        case 1: return turn + "Same"
        case 2: return turn + "Relative"
        case 4: return turn + "Diagonal"
        case 3, 5: return turn + steps
        default: return turn
        }
    }
    private var pace: String { match.octave < 0 ? "½ " : match.octave > 0 ? "2× " : "" }
    private var pitch: String {
        let value = (Double(match.pitch) * 10).rounded() / 10
        return value == 0 ? "0%" : (value > 0 ? "+" : "−") + abs(value).formatted(.number.precision(.fractionLength(1))) + "%"
    }
    private var key: String { CueKernel.camelot(song.key) == nil ? "–" : CueKernel.label(song.key, shift: Int(match.shift), camelot: camelot) }
    private var tempo: String { song.tempo.formatted(.number.precision(.fractionLength(0...2))) }
    private var keyHint: String {
        switch match.relation {
        case 1: return "Same key"
        case 2: return "Relative major or minor"
        case 3: return "One step \(match.steps > 0 ? "up" : "down") the wheel"
        case 4: return "One step \(match.steps > 0 ? "up" : "down") the wheel in the other mode"
        case 5: return "Two steps \(match.steps > 0 ? "up" : "down") the wheel"
        case 6: return "Far on the wheel"
        default: return "Key not compared"
        }
    }
    private var spoken: String {
        var words = ["\(key), \(keyHint)", "\(tempo) BPM, \(tempoHint)"]
        if match.shift != 0 { words.append("Sounds \(abs(match.shift)) semitone\(abs(match.shift) == 1 ? "" : "s") \(match.shift > 0 ? "higher" : "lower")") }
        if match.energy < 255 { words.append(MatchEnergy.words(Int(match.energy))) }
        if match.sets > 0 { words.append("In \(match.sets) of your sets together") }
        if match.heard > 0 { words.append("Already played") }
        if !match.reasons.isEmpty { words.append("Here because: " + match.reasons) }
        return words.joined(separator: ". ")
    }
    private var tempoHint: String {
        let time = match.octave < 0 ? " at half time" : match.octave > 0 ? " at double time" : ""
        return pitch == "0%" ? "Same tempo" + time : "Needs \(pitch) to reach \(bpm.formatted(.number.precision(.fractionLength(0...2)))) BPM" + time
    }

    private var content: some View {
        HStack(spacing: 10) {
            HStack(spacing: 5) {
                MatchCover(path: song.path, artwork: song.artwork, override: song.artOverride, side: 34)
                MatchEnergy(energy: match.energy == 255 ? nil : Int(match.energy), height: 34)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(song.title).font(Theme.text(13.5, .medium))
                HStack(spacing: 5) {
                    if match.sets > 0, !paired { MatchMark(height: 8).foregroundStyle(Theme.tertiary) }
                    Text(song.artist).font(Theme.text(12.5)).foregroundStyle(Theme.secondary)
                }
            }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .trailing, spacing: 2) {
                pair(relation, key).foregroundStyle((1...3).contains(match.relation) ? Theme.ink : Theme.secondary)
                pair(pace + pitch, tempo).foregroundStyle(Theme.secondary)
            }.fixedSize()
        }
        .opacity(match.heard > 0 ? 0.45 : 1)
        .padding(.horizontal, 14).frame(height: 46)
        .background(picked ? Color(white: 0.136) : hover ? Theme.hover : .clear)
        .contentShape(Rectangle())
    }

    private var gestures: some View {
        content
            .onHover { hover = $0 }
            .draggable(DeckDropTarget.prefix + song.id) { card }
            .onTapGesture(count: 2, perform: load)
            .simultaneousGesture(TapGesture().onEnded(select))
    }

    var body: some View {
        gestures
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(song.title + ", " + song.artist))
            .accessibilityValue(Text(spoken))
            .accessibilityHint(Text("Double-click to load on deck \(target)"))
            .accessibilityAddTraits(picked ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction(.default, select)
            .accessibilityAction(named: "Load on deck \(target)", load)
    }

    private func pair(_ note: String, _ value: String) -> some View {
        HStack(spacing: 7) {
            Text(note).font(Theme.text(11.5)).foregroundStyle(Theme.tertiary)
            Text(value).font(Theme.text(13, .medium)).frame(minWidth: 30, alignment: .trailing).fixedSize()
        }.monospacedDigit().lineLimit(1)
    }

    private var card: some View {
        HStack(spacing: 10) {
            MatchCover(path: song.path, artwork: song.artwork, override: song.artOverride, side: 30)
            VStack(alignment: .leading) {
                Text(song.title).fontWeight(.medium)
                Text(song.artist).foregroundStyle(Theme.secondary)
            }
        }.lineLimit(1).frame(maxWidth: 280, alignment: .leading).padding(10).background(.black).foregroundStyle(.white).font(Theme.text(13.5))
    }
}

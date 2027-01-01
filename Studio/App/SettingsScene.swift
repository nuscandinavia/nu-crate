import SwiftUI
import StudioKit

@_silgen_name("nu_studio_passage")
private func fillScene(_ out: UnsafeMutablePointer<Float>, _ count: Int, _ rate: Double, _ beat: Double, _ drop: Double)

enum SceneMotion {
    static let change = Animation.easeInOut(duration: 0.22)
    static let light = Animation.easeOut(duration: 0.15)
}

enum SceneInk {
    static let line = Color(white: 0.42), rail = Color(white: 0.13), dim = 0.35
    static let label = Theme.text(12.5, .medium).monospacedDigit()
}

struct SceneValues: VectorArithmetic {
    var list = [Double]()
    static let zero = SceneValues()
    subscript(_ n: Int) -> Double { n < list.count ? list[n] : 0 }
    private static func join(_ a: Self, _ b: Self, _ sign: Double) -> Self {
        SceneValues(list: (0..<max(a.list.count, b.list.count)).map { a[$0] + sign * b[$0] })
    }
    static func + (a: Self, b: Self) -> Self { join(a, b, 1) }
    static func - (a: Self, b: Self) -> Self { join(a, b, -1) }
    mutating func scale(by factor: Double) { list = list.map { $0 * factor } }
    var magnitudeSquared: Double { list.reduce(0) { $0 + $1 * $1 } }
}

func between(_ a: Double, _ b: Double, _ t: Double) -> Double { a + (b - a) * t }

@MainActor final class SceneFocus: ObservableObject {
    static let shared = SceneFocus()
    @Published private(set) var row = ""
    private var next: Task<Void, Never>?
    private var touched = Set<String>()

    func hover(_ name: String, _ inside: Bool) {
        next?.cancel()
        next = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(inside ? 60 : 220))
            if !Task.isCancelled { self?.set(inside ? name : "") }
        }
    }
    func touch(_ name: String) {
        next?.cancel()
        touched.insert(name)
        guard touched.count == 1 else { return }
        DispatchQueue.main.async { [self] in
            set(touched.count == 1 ? name : "")
            touched = []
        }
    }
    func rest() {
        next?.cancel()
        set("")
    }
    private func set(_ name: String) { if row != name { row = name } }
}

extension View {
    func lights<Value: Equatable>(_ row: String, _ value: Value) -> some View {
        padding(.vertical, 5).contentShape(Rectangle()).onHover { SceneFocus.shared.hover(row, $0) }.padding(.vertical, -5)
            .onChange(of: value) { SceneFocus.shared.touch(row) }
    }
    func lights(_ row: String) -> some View { lights(row, 0) }
}

struct SettingsScene<Drawing: View>: View {
    let label: String
    var name = ""
    let text: String
    let height: CGFloat
    @ViewBuilder let drawing: Drawing

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                if !name.isEmpty { Text(name).fontWeight(.medium).foregroundStyle(Theme.ink) }
                Worded(text).foregroundStyle(Theme.secondary)
            }.font(Theme.text(13)).monospacedDigit().lineLimit(1).frame(height: 18).frame(maxWidth: .infinity, alignment: .leading).accessibilityHidden(true)
            drawing.frame(maxWidth: .infinity, alignment: .topLeading).frame(height: height, alignment: .topLeading)
                .accessibilityElement(children: .ignore).accessibilityAddTraits(.isImage).accessibilityLabel(label)
                .accessibilityValue(name.isEmpty ? text : name + ". " + text)
        }
    }
}

struct SceneCards<Value: Hashable, Drawing: View>: View {
    let label: String
    let values: [Value]
    @Binding var value: Value
    var height: CGFloat = 68
    let title: (Value) -> String
    var note: (Value) -> String? = { _ in nil }
    @ViewBuilder let drawing: (Value) -> Drawing

    var body: some View {
        HStack(spacing: 10) {
            ForEach(values, id: \.self) { item in
                SettingsCard(name: title(item), note: note(item), spoken: label + " " + title(item), on: value == item, height: height) { value = item } drawing: { drawing(item) }
            }
        }.accessibilityElement(children: .contain).accessibilityLabel(label)
    }
}

final class SceneSound: @unchecked Sendable {
    static let bpm = 174.0, beat = 60 / bpm
    private static let rate = 11_025.0, lead = 76.0, length = 156.0
    private let bands: WaveBands, song: WaveBands, pcm: [Float], loudest: Double
    private let start = Double(ProfileTrack.example.anchors["drop1"] ?? 48) * 4
    private let cues: StudioGrid
    let marks: [StudioGrid.Cue], long: Double
    let pads: [String: Color]

    private init() {
        var sound = [Float](repeating: 0, count: Int(Self.rate * Self.beat * Self.length))
        fillScene(&sound, sound.count, Self.rate, Self.beat, Self.lead * Self.beat)
        let drop = Int(Self.lead * Self.beat * Self.rate)
        func lift(_ part: Range<Int>, _ goal: Float) {
            let top = part.reduce(Float(0.001)) { max($0, abs(sound[$1])) }
            for n in part { sound[n] *= goal / top }
        }
        for n in 0..<drop {
            let beat = Double(n) / Double(drop) * Self.lead, phase = beat - beat.rounded(.down), rise = 0.45 + 0.55 * max(0, 1 - (Self.lead - beat) / 32)
            sound[n] *= Float(rise * (1 - 0.8 * exp(-3.5 * phase)))
        }
        lift(0..<drop, 0.62)
        lift(drop..<sound.count, 0.98)
        pcm = sound
        loudest = Double(sound.reduce(0) { max($0, abs($1)) })
        bands = WaveBands.build(sound, Self.rate) ?? WaveBands()
        let track = ProfileTrack.example, profile = CueProfile.all.first
        song = ProfileWave.bands(track)
        let plan = profile.map { ProfilePlan($0, on: track) }
        func voiced(_ bar: Int) -> Bool { plan.map { $0.voiced(bar, among: $0.memory, on: track) } ?? false }
        let hot = (plan?.hot ?? [:]).sorted { $0.key < $1.key }
        cues = StudioGrid(bpm: track.bpm, origin: 0, cues: hot.map { .init(slot: $0.key, at: Double($0.value) * track.bar, pink: voiced($0.value)) }
        )
        marks = (hot.map { ($0.key, $0.value) } + (plan?.memory ?? []).map { ("M", $0) }).map { StudioGrid.Cue(slot: $0.0, at: Double($0.1) * track.bar, pink: voiced($0.1)) }
        long = Double(track.bars) * track.bar
        pads = Dictionary(uniqueKeysWithValues: hot.map { ($0.key, Color(cgColor: voiced($0.value) ? DeckPaint.pink : DeckPaint.blue)) })
    }
    private static let making = Task.detached(priority: .userInitiated) { SceneSound() }
    @MainActor private(set) static var made: SceneSound?
    @MainActor @discardableResult static func load() async -> SceneSound {
        let ready = await making.value
        made = ready
        return ready
    }

    private let lock = NSLock()
    private var kept = [(key: [Double], image: CGImage)]()
    private func keep(_ key: [Double], _ draw: () -> CGImage?) -> CGImage? {
        lock.lock()
        defer { lock.unlock() }
        if let hit = kept.first(where: { $0.key == key }) { return hit.image }
        guard let image = draw() else { return nil }
        if kept.count > 15 { kept.removeFirst() }
        kept.append((key, image))
        return image
    }

    func image(from first: Double, span: Double, height: Double, width: Double, scale: Double, colored: Bool = false) -> CGImage? {
        keep([0, first, span, height, width, scale, colored ? 1 : 0]) { paint(first, span, height, width, scale, colored) }
    }
    private func paint(_ first: Double, _ span: Double, _ height: Double, _ width: Double, _ scale: Double, _ colored: Bool) -> CGImage? {
        let wide = first < -Self.lead || first + span > Self.length - Self.lead
        let axis = WaveAxis(start: (first + (wide ? start : Self.lead)) * Self.beat, span: span * Self.beat, width: width)
        return DeckPaint.image(bands: wide ? song : bands, axis: axis, height: height, pixels: scale, version: StudioGrid(bpm: Self.bpm, origin: 1e6, cues: []),
                               overview: false, traces: axis.span <= 0.375 && !wide ? [trace(axis, height)] : [], tones: !colored ? [] : wide ? tones : around)
    }
    func sum(_ at: Double, _ share: Double, _ a: Double, _ b: Double) -> Double {
        let bar = 4 * Self.beat * Self.rate, first = Int(Self.lead * Self.beat * Self.rate + at * bar), later = Int(2 * bar)
        let count = max(1, Int(share * bar)), one = Float(a), two = Float(b)
        guard first >= 0, first + later + count <= pcm.count else { return 0 }
        var top: Float = 0
        for n in first..<first + count { top = max(top, abs(pcm[n] * one + pcm[n + later] * two)) }
        return Double(top) / loudest
    }
    private var tones: [WaveTone] { StudioGrid(bpm: Self.bpm, origin: 0, cues: marks).tones }
    private var around: [WaveTone] {
        let drop = start * Self.beat, all = tones
        guard let after = all.last(where: { $0.at <= drop + 0.01 }), let before = all.last(where: { $0.at < drop - 0.01 }) else { return [] }
        return [WaveTone(at: 0, rgb: before.rgb), WaveTone(at: Self.lead * Self.beat, rgb: after.rgb)]
    }
    func sweep(_ size: CGSize, scale: Double, shape: WaveShape, ink: SceneSections.Ink) -> CGImage? {
        keep([2, size.width, size.height, scale, shape == .half ? 1 : 0, Double(ink.rawValue)]) {
            DeckPaint.image(bands: song, axis: WaveAxis(start: 0, span: long, width: size.width), height: size.height, pixels: scale, version: StudioGrid(bpm: Self.bpm, origin: 0, cues: []),
                            overview: true, shape: shape, duration: long, tones: ink == .bands ? [] : ink == .cues ? tones : [WaveTone(at: 0, rgb: 0xffffff)])
        }
    }
    func strip(_ size: CGSize, scale: Double, shape: WaveShape, guides: Bool, cues shown: Bool = true, colored: Bool = false) -> CGImage? {
        let track = ProfileTrack.example
        return keep([1, size.width, size.height, scale, shape == .half ? 1 : 0, guides ? 1 : 0, shown ? 1 : 0, colored ? 1 : 0]) {
            DeckPaint.image(bands: song, axis: WaveAxis(start: 0, span: long, width: size.width), height: size.height, pixels: scale,
                            version: shown ? cues : StudioGrid(bpm: track.bpm, origin: 0, cues: []), overview: true, shape: shape, ghosts: guides, duration: long, tones: colored ? tones : [])
        }
    }
    private func trace(_ axis: WaveAxis, _ height: Double) -> CGPath {
        let path = CGMutablePath(), low = max(0, Int(axis.start * Self.rate) - 1), high = min(pcm.count, Int((axis.start + axis.span) * Self.rate) + 2)
        guard low < high else { return path }
        path.addLines(between: (low..<high).map { CGPoint(x: axis.x(Double($0) / Self.rate), y: height * (0.5 + 0.36 * Double(max(-1, min(1, pcm[$0]))))) })
        return path
    }
}

struct SceneLane: View, Animatable {
    let sound: SceneSound?
    var middle, span: Double
    var shift = 0.0
    var ticks = true
    var animatableData: AnimatablePair<Double, Double> {
        get { AnimatablePair(middle, log2(span)) }
        set { (middle, span) = (newValue.first, exp2(newValue.second)) }
    }
    @Environment(\.displayScale) private var scale

    var body: some View {
        Canvas { g, size in
            if let sound { Self.draw(g, size, sound, from: middle - span / 2, span: span, shift: shift, scale: scale, ticks: ticks) }
        }
    }

    static func draw(_ g: GraphicsContext, _ size: CGSize, _ sound: SceneSound, from: Double, span: Double, shift: Double = 0, scale: Double, ticks: Bool = true, colored: Double = 0) {
        guard size.width > 1, size.height > 1 else { return }
        for (tinted, share) in [(false, colored < 1 ? 1 : 0), (true, colored)] where share > 0 {
            guard let image = sound.image(from: from + shift, span: span, height: size.height, width: size.width, scale: scale, colored: tinted) else { continue }
            var part = g
            part.opacity *= share
            part.draw(Image(decorative: image, scale: scale), in: CGRect(origin: .zero, size: size))
        }
        guard ticks else { return }
        let gap = size.width / span, step = [1, 4, 16, 64].first { $0 * gap >= 9 } ?? 256.0
        var bars = Path(), beats = Path()
        for k in stride(from: (from / step).rounded(.up) * step, through: from + span, by: step) {
            let x = ((k - from) * gap * scale).rounded() / scale
            if k.truncatingRemainder(dividingBy: step * 4) == 0 { bars.addRect(CGRect(x: x, y: 0, width: 1, height: size.height)) }
            else { for y in [0, size.height - 4] { beats.addRect(CGRect(x: x, y: y, width: 1, height: 4)) } }
        }
        g.fill(beats, with: .color(Color(white: 0.5)))
        g.fill(bars, with: .color(.white.opacity(0.42)))
    }
}

struct SceneHead: View {
    var body: some View {
        Canvas { g, size in Self.draw(g, size.width / 2, 0...size.height) }.frame(width: 9)
    }

    static func draw(_ g: GraphicsContext, _ x: Double, _ y: ClosedRange<Double>) {
        func bar(_ wide: Double, _ from: Double, _ to: Double, _ ink: Color) { g.fill(Path(CGRect(x: x - wide / 2, y: from, width: wide, height: to - from)), with: .color(ink)) }
        bar(5, y.lowerBound, y.upperBound, .black)
        bar(2.25, y.lowerBound, y.upperBound, .white)
        bar(9, y.lowerBound, y.lowerBound + 3, .white)
        bar(9, y.upperBound - 3, y.upperBound, .white)
    }
}

struct SceneArc: Shape {
    var from, to: CGFloat
    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(from, to) }
        set { (from, to) = (newValue.first, newValue.second) }
    }

    func path(in area: CGRect) -> Path {
        Path { p in
            let side = min(14, abs(to - from) / 2), way: CGFloat = to < from ? -1 : 1
            p.move(to: CGPoint(x: from, y: area.maxY))
            p.addQuadCurve(to: CGPoint(x: from + way * side, y: area.minY), control: CGPoint(x: from, y: area.minY))
            p.addLine(to: CGPoint(x: to - way * side, y: area.minY))
            p.addQuadCurve(to: CGPoint(x: to, y: area.maxY), control: CGPoint(x: to, y: area.minY))
            p.move(to: CGPoint(x: to - 4, y: area.maxY - 5))
            p.addLine(to: CGPoint(x: to, y: area.maxY))
            p.addLine(to: CGPoint(x: to + 4, y: area.maxY - 5))
        }
    }
}

struct SceneBadge: View {
    let slot: String
    let ink: Color
    var side: CGFloat = 17

    var body: some View {
        Text(slot).font(.system(size: 13, weight: .bold)).foregroundStyle(.black).frame(width: side, height: side).background(ink)
    }
}

struct SceneKey: View {
    let text: String
    var on = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        Text(text).font(Theme.text(12.5, .semibold).monospacedDigit()).foregroundStyle(on ? Color.black : Theme.ink).lineLimit(1).fixedSize()
            .padding(.horizontal, 7).frame(height: 20).background(shape.fill(on ? Theme.ink : .black)).overlay(shape.strokeBorder(on ? .clear : SceneInk.line))
    }
}

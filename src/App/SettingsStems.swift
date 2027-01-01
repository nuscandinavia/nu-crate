import SwiftUI
import StudioKit

@_silgen_name("nu_stems_scene")
private func fillPart(_ part: Int, _ out: UnsafeMutablePointer<Float>, _ count: Int, _ rate: Double, _ beat: Double)

struct SettingsStems: View, SettingsPane {
    @ObservedObject private var stems = Stems.shared
    @ObservedObject private var fetch = StemFetch.shared
    @AppStorage(Stems.key) private var on = false
    @AppStorage(Stems.limitKey) private var limit = Stems.standard
    @AppStorage(Stems.aheadKey) private var ahead = true
    @AppStorage(StemGlue.key) private var glue = StemGlue.standard
    @AppStorage(StemGlue.depthKey) private var depth = StemGlue.usual
    @State private var asking = false
    private var missing: String? { StemEngine.missing() }

    var body: some View {
        HStack(spacing: 14) {
            Text("Stems").font(Theme.brand(16)).accessibilityHidden(true)
            Spacer()
            Toggle("Stems", isOn: $on).toggleStyle(.switch).labelsHidden().disabled(missing != nil && !on)
        }
        if let problem = missing ?? stems.problem { note(problem) }
        if AnalysisEngine.included, !fetch.here { StemOffer() }
        SettingsScene(label: "Stems", name: on ? "On" : "Off", text: on ? "Vocals, instruments, bass, drums · separate level per deck" : "Full mix only", height: StemScene.height) {
            StemScene(on: on)
        }.padding(.top, 2)
        Group {
            divider()
            check(StemGlue.title, $glue)
            note("Kick-triggered ducking · decks with bass and drums off")
            Group {
                GlueScene(amount: glue ? StemGlue.bounded(depth) : 0).padding(.top, 10).padding(.bottom, 4).animation(SceneMotion.change, value: glue)
                    .accessibilityHidden(true)
                row("Depth") {
                    LevelRow(label: "Depth", value: Binding(get: { StemGlue.part(depth) }, set: { depth = StemGlue.depth($0) }), usual: StemGlue.part(StemGlue.usual),
                             text: StemGlue.name(depth), spoken: "Sidechain depth").frame(width: 300)
                }
            }.disabled(!glue).opacity(glue ? 1 : 0.5)
        }.disabled(!on).opacity(on ? 1 : 0.5)
        Group {
            divider()
            check("Pre-render stems", $ahead).onChange(of: ahead) { stems.plan() }
            note("Tag List · tracks next to the loaded ones")
            if stems.making > 0 { making }
            divider()
            row("Cache limit") {
                StudioSegments(label: "Cache limit", values: Stems.limits, value: $limit) { "\($0) GB" }
            }
            StemSpace(used: stems.used, limit: limit)
            row(asking ? "Delete stems of \(count)?" : "At the limit · oldest stems deleted first", spoken: true) {
                if asking {
                    Button { asking = false } label: { Text("Cancel").outline() }
                    Button { asking = false; stems.deleteAll() } label: { Text("Delete").outline(true) }
                } else {
                    Button { asking = true } label: { Text("Delete all stems").outline() }.disabled(stems.used.songs == 0).opacity(stems.used.songs == 0 ? 0.5 : 1)
                }
            }
        }.disabled(!on && !(stems.used.songs > 0)).opacity(on || stems.used.songs > 0 ? 1 : 0.5)
        .onAppear { stems.measure() }
    }

    private var count: String { trackCount(stems.used.songs) }
    private var making: some View {
        row(preparing, spoken: true) {
            Button { stems.cancel() } label: { Text("Cancel").outline() }
        }
    }
    private var preparing: String { "Rendering \(trackCount(stems.making))" }
}

private struct StemSpace: View {
    let used: Stems.Used
    let limit: Int
    private var part: Double { min(1, Double(used.bytes) / Double(limit * 1_000_000_000)) }
    private var size: String { used.bytes.formatted(.byteCount(style: .file)) }
    private var words: String { used.songs == 0 ? "Empty" : size + " · " + trackCount(used.songs) }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            GeometryReader { area in
                ZStack(alignment: .leading) {
                    Capsule(style: .circular).fill(SceneInk.rail)
                    Capsule(style: .circular).fill(Theme.ink).frame(width: used.bytes == 0 ? 0 : max(10, area.size.width * part))
                }
            }.frame(height: 10).animation(SceneMotion.change, value: part)
            HStack {
                Text(words)
                Spacer()
                Text("\(limit) GB")
            }.font(SceneInk.label).foregroundStyle(Theme.secondary)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .ignore).accessibilityLabel("Space used by stems").accessibilityValue("\(words) of \(limit) GB")
    }
}

struct StemKnobSketch: View {
    var body: some View {
        Canvas { g, size in
            for (n, turn) in [-135.0, 0, 0].enumerated() {
                let middle = CGPoint(x: size.width * (0.24 + 0.26 * Double(n)), y: size.height * 0.54), wide = min(size.height * 0.31, 17)
                var rail = Path(), tick = Path()
                rail.addArc(center: middle, radius: wide, startAngle: .degrees(135), endAngle: .degrees(45), clockwise: false)
                g.stroke(rail, with: .color(Color(white: 0.3)), style: StrokeStyle(lineWidth: 2, lineCap: .round))
                let way = (turn - 90) * .pi / 180, end = { (far: Double) in CGPoint(x: middle.x + cos(way) * wide * far, y: middle.y + sin(way) * wide * far) }
                tick.move(to: end(0.25)); tick.addLine(to: end(0.72))
                g.fill(Path(ellipseIn: CGRect(x: middle.x - wide * 0.74, y: middle.y - wide * 0.74, width: wide * 1.48, height: wide * 1.48)), with: .color(Color(white: 0.13)))
                g.stroke(tick, with: .color(Theme.ink), style: StrokeStyle(lineWidth: 2, lineCap: .round))
            }
        }.accessibilityHidden(true)
    }
}

private struct StemScene: View {
    static let lane: CGFloat = 34, gap: CGFloat = 7, height = 4 * lane + 3 * gap
    private static let side = StemInk.side, move = Animation.timingCurve(0.16, 0.84, 0.3, 1, duration: 0.3), swap = Animation.linear(duration: 0.09)
    let on: Bool
    @State private var pictures: Pictures?
    @Environment(\.displayScale) private var scale

    struct Pictures: @unchecked Sendable {
        let song: CGImage, parts: [CGImage]

        static func make(_ width: Double, _ scale: Double) -> Pictures? {
            let rate = 11_025.0, beat = 60 / 174.0, count = Int(16 * beat * rate)
            var song = [Float](repeating: 0, count: count)
            func image(_ sound: [Float], _ height: Double, _ tones: [WaveTone] = []) -> CGImage? {
                guard let bands = WaveBands.build(sound, rate) else { return nil }
                return DeckPaint.image(bands: bands, axis: WaveAxis(start: 0, span: 16 * beat, width: width), height: height, pixels: scale,
                                       version: StudioGrid(bpm: 174, origin: 1e6, cues: []), overview: false, tones: tones)
            }
            let parts = (0..<4).compactMap { part -> CGImage? in
                var sound = [Float](repeating: 0, count: count)
                fillPart(part, &sound, count, rate, beat)
                for i in song.indices { song[i] += sound[i] }
                return image(sound, lane, StemInk.tones(StemPart(rawValue: part) == .vocals))
            }
            guard parts.count == 4, let whole = image(song.map { $0 * 0.7 }, height * 0.72) else { return nil }
            return Pictures(song: whole, parts: parts)
        }
    }

    var body: some View {
        GeometryReader { area in
            let wide = area.size.width - Self.side, middle = Self.height / 2
            ZStack(alignment: .topLeading) {
                if let pictures {
                    Image(decorative: pictures.song, scale: scale).resizable()
                        .frame(width: area.size.width, height: Self.height * 0.72)
                        .position(x: area.size.width / 2, y: middle).opacity(on ? 0 : 1).animation(on ? Self.swap : Self.swap.delay(0.03), value: on)
                    ForEach(StemPart.allCases) { part in
                        let y = Self.lane / 2 + CGFloat(part.rawValue) * (Self.lane + Self.gap)
                        Image(decorative: pictures.parts[part.rawValue], scale: scale).resizable()
                            .frame(width: wide, height: Self.lane)
                            .position(x: Self.side + wide / 2, y: on ? y : middle).opacity(on ? 1 : 0).animation(Self.swap, value: on)
                        StemName(name: part.name, vocals: part == .vocals).font(SceneInk.label).foregroundStyle(Theme.ink)
                            .position(x: Self.side / 2, y: y).opacity(on ? 1 : 0).animation(on ? Self.swap.delay(0.08) : Self.swap, value: on)
                    }
                }
            }
            .animation(Self.move, value: on)
            .task(id: area.size.width) {
                let scale = scale, size = Double(wide)
                pictures = await Task.detached(priority: .userInitiated) { Pictures.make(size, scale) }.value
            }
        }
    }
}

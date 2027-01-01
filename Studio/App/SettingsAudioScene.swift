import SwiftUI
import StudioKit

struct SettingsAudioScene: View {
    static let height: CGFloat = 128, side: CGFloat = 132
    static let tracks = [Loudness(level: -12, peak: -6), Loudness(level: -6, peak: 0)]
    @ObservedObject private var focus = SceneFocus.shared
    @ObservedObject private var audio = AudioOutputs.shared
    @ObservedObject private var phones = Headphones.shared
    @ObservedObject private var booth = Booth.shared
    @ObservedObject private var mic = Microphone.shared
    @AppStorage("studio.headroom") private var headroom = 6
    @AppStorage(Loudness.key) private var auto = false
    @AppStorage(MasterLimiter.key) private var limiter = MasterLimiter.standard
    @State private var sound = SceneSound.made

    private var speakers: String {
        if audio.chosen.isEmpty || audio.missing != nil || audio.refused { return audio.standard.isEmpty ? "System default" : audio.standard }
        return audio.devices.first { $0.uid == audio.chosen }?.name ?? "System default"
    }
    private var ears: String {
        if !phones.active { return "Off" }
        if phones.divided { return "Left channel" }
        return phones.outputs.first { $0.code == phones.chosen }?.title ?? phones.title
    }
    private var caption: String {
        switch focus.row {
        case "Master output": return speakers
        case "Headphone output": return phones.active ? ears : "Off · master output only"
        case "Cue / master": return phones.mix < 0.005 ? "Cued decks only" : phones.mix > 0.995 ? "Master only" : "Cued decks + master"
        case "Preview level": return phones.active ? "Headphones only" : SongPreview.worn ? "Master headphones · mix ducked during preview" : "Speakers · only while decks are stopped"
        case "Split cue": return phones.apart ? "Cue left · master right" : "Cue + master in both ears"
        case "Pre-EQ cue": return phones.early ? "Cue tap before EQ and filter" : "Cue tap after EQ and filter"
        case "Booth output": return booth.active ? booth.title : "Off"
        case "Booth level": return "Independent of master level"
        case "Input": return mic.active ? mic.title : "Off"
        case "Mic level": return "Gain before the limiter"
        case "Talkover": return mic.over ? "Music −12 dB while speaking" : "No ducking"
        case "Mic in the booth": return mic.room ? "Mic in booth output · feedback risk" : "Mic in master and recording only"
        case "Headroom": return headroom != 0 ? "6 dB margin · two full-scale tracks without clipping" : limiter ? "No margin · peaks caught by the limiter" : "No margin · two loud tracks clip"
        case "Limiter": return limiter ? "0 dBFS ceiling · 1.25 ms look-ahead" : "Peaks above 0 dBFS clip"
        case "Auto gain": return auto ? "Target −6 LUFS short-term · trim stays active" : "Original track level"
        default: return "Signal path · decks to outputs"
        }
    }

    var body: some View {
        let row = focus.row, dim = SceneInk.dim
        func light(_ rows: String...) -> Double { row.isEmpty || rows.contains(row) ? 1 : dim }
        let ways = booth.active ? 3 : 2, heard = light("Headphone output", "Headphone level", "Cue / master", "Preview level", "Split cue", "Pre-EQ cue")
        let gains = Self.tracks.map { MixKernel.gain($0.peak + (auto ? $0.gain(headroom: Double(headroom)) : 0)) }
        return SettingsScene(label: "Picture of the sound", name: row, text: caption, height: Self.height) {
            ZStack(alignment: .trailing) {
                SoundPath(sound: sound, values: SceneValues(list: gains + [MixKernel.gain(-Double(headroom)), phones.active ? 1 : 0, light("Auto gain", "Headroom", "Limiter"), light("Headroom", "Limiter"), light("Master output"), heard, limiter ? 1 : 0, booth.active ? 1 : 0, light("Booth output", "Booth level", "Mic in the booth")]))
                VStack(alignment: .leading, spacing: 0) {
                    place(SongPreview.worn ? "headphones" : "hifispeaker.fill", "Output", speakers, true, ways).opacity(light("Master output"))
                    place("headphones", "Headphones", ears, phones.active, ways).opacity(heard)
                    if booth.active { place("hifispeaker", "Booth", booth.title, booth.connected, ways).opacity(light("Booth output", "Booth level", "Mic in the booth")) }
                }.frame(width: Self.side)
            }.animation(SceneMotion.change, value: [Double(headroom), auto ? 1 : 0, limiter ? 1 : 0, phones.active ? 1 : 0, booth.active ? 1 : 0, sound == nil ? 0 : 1]).animation(SceneMotion.light, value: row)
        }
        .task { if sound == nil { sound = await SceneSound.load() } }
    }

    private func place(_ symbol: String, _ title: String, _ name: String, _ on: Bool, _ ways: Int) -> some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).font(.system(size: 22, weight: .regular)).foregroundStyle(on ? Theme.ink : Theme.tertiary).frame(width: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(Theme.secondary).lineLimit(1).minimumScaleFactor(0.9)
                Text(name).fontWeight(.medium).foregroundStyle(on ? Theme.ink : Theme.tertiary).lineLimit(ways > 2 ? 1 : 2).minimumScaleFactor(0.9)
            }.font(Theme.text(12.5)).frame(maxWidth: .infinity, alignment: .leading)
        }.frame(height: Self.height / CGFloat(ways))
    }
}

private struct SoundPath: View, Animatable {
    let sound: SceneSound?
    var values: SceneValues
    var animatableData: SceneValues { get { values } set { values = newValue } }
    @Environment(\.displayScale) private var scale

    var body: some View {
        Canvas { g, size in
            let deck = Double(SettingsAudioScene.side), half = Double(size.height) / 2, wide = 225.0, start = (Double(size.width) - wide) / 2, end = start + wide, out = Double(size.width) - deck - 6
            for n in 0..<2 {
                let box = CGRect(x: 22, y: Double(n) * half + 4, width: deck - 22, height: half - 8)
                var part = g
                part.opacity = values[4]
                part.draw(Text("\(n + 1)").font(SceneInk.label).foregroundStyle(Theme.secondary), at: CGPoint(x: 5, y: box.midY))
                if let image = sound?.image(from: Double(n) * 8, span: 8, height: box.height, width: box.width, scale: scale) {
                    let tall = box.height * min(1, values[n])
                    part.draw(Image(decorative: image, scale: scale), in: CGRect(x: box.minX, y: box.midY - tall / 2, width: box.width, height: tall))
                }
                wire(part, CGPoint(x: deck + 6, y: box.midY), CGPoint(x: start - 6, y: half), 1)
            }
            var sum = g
            sum.opacity = values[5]
            if let sound {
                let room = 40.0, top = half - room, columns = Int(wide / 3)
                var body = Path(), lost = Path()
                for n in 0..<columns {
                    let level = sound.sum(Double(n) / Double(columns), 1 / Double(columns), values[0], values[1]) * values[2]
                    let x = start + Double(n) * 3, inside = min(1, level) * room, over = min(24, max(0, level - 1) * room) * (1 - values[8])
                    body.addRect(CGRect(x: x, y: half - inside, width: 2, height: 2 * inside))
                    if over > 0 { for y in [top - over, half + room] { lost.addRect(CGRect(x: x, y: y, width: 2, height: over)) } }
                }
                sum.fill(body, with: .color(Color(white: 0.8)))
                sum.fill(lost, with: .color(Color(white: 0.5)))
                for y in [top, half + room] { sum.fill(Path(CGRect(x: start - 6, y: y - 0.75, width: wide + 12, height: 1.5)), with: .color(.white)) }
            }
            var speakers = g, ears = g
            speakers.opacity = values[6]
            ears.opacity = values[7] * between(0.45, 1, values[3])
            let room = values[9], full = Double(size.height)
            wire(speakers, CGPoint(x: end + 6, y: half), CGPoint(x: out, y: full * between(1 / 4, 1 / 6, room)), 1)
            wire(ears, CGPoint(x: end + 6, y: half), CGPoint(x: out, y: full * between(3 / 4, 1 / 2, room)), values[3])
            if room > 0 {
                var booth = g
                booth.opacity = values[10] * room
                wire(booth, CGPoint(x: end + 6, y: half), CGPoint(x: out, y: full * 5 / 6), 1)
            }
        }.accessibilityHidden(true)
    }

    private func wire(_ g: GraphicsContext, _ a: CGPoint, _ b: CGPoint, _ on: Double) {
        let x = (a.x + b.x) / 2
        g.stroke(Path { p in
            p.move(to: a)
            p.addCurve(to: b, control1: CGPoint(x: x, y: a.y), control2: CGPoint(x: x, y: b.y))
        }, with: .color(Color(white: 0.6)), style: StrokeStyle(lineWidth: 1.5, lineCap: .round, dash: on > 0.5 ? [] : [2, 5]))
    }
}

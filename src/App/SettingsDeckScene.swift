import SwiftUI
import StudioKit

struct SettingsDeckScene: View {
    static let stage: CGFloat = 84, map: CGFloat = 96, height = stage + 16 + map
    let count: Int
    @ObservedObject private var focus = SceneFocus.shared
    @AppStorage("studio.showMixer") private var mixer = true
    @AppStorage(Effects.shownKey) private var effects = true
    @AppStorage(Headphones.shownKey) private var phones = true
    @AppStorage("studio.showPads") private var pads = true
    @AppStorage("studio.keyLock") private var keyLock = true
    @AppStorage(EQMode.key) private var eqMode = EQMode.standard
    @AppStorage(FilterPeak.key) private var peak = FilterPeak.standard
    @AppStorage(LoadLock.key) private var protect = LoadLock.usual
    @AppStorage("studio.zoom") private var zoom = 1
    @AppStorage("studio.quantizeBeats") private var quantize = 1
    @AppStorage(BeatJump.key) private var jump = BeatJump.usual
    @AppStorage("studio.cueWaits") private var waits = true
    @AppStorage("studio.cueGrace") private var grace = 60.0
    @AppStorage("studio.crossfader") private var crossfader = true
    @AppStorage(Deck.tempoRangeKey) private var tempo = 10
    @AppStorage(Deck.tempoSnapKey) private var snap = true
    @AppStorage("studio.ghostCues") private var guides = true
    @AppStorage(WaveShape.key) private var shape = WaveShape.standard
    @AppStorage(WaveTone.key) private var colored = false
    @AppStorage(CueKernel.notation) private var camelot = true
    @State private var sound = SceneSound.made

    private enum Stage { case lanes, jump, landing, ruler, sections }
    private var stage: Stage {
        switch focus.row {
        case "Beat jump": .jump
        case "Quantize to", "Hot cue quantize", "Late press margin": .landing
        case "Tempo range", "Master tempo on launch": .ruler
        case "Section colors": .sections
        default: .lanes
        }
    }
    private static let below = Set(["Hot cue pads", "Load lock on playing decks", "EQ mode", "Filter resonance", "Center mixer", "Effects", "Headphones", "Crossfader", "Crossfader curve", "Shape", "16-bar guides in overview"])

    private var rate: Double {
        let bpm = SceneSound.bpm, range = Double(tempo) / 100, wanted = 1 + 0.6 * range
        return snap ? MixKernel.wholeTempo(bpm, from: 1, to: wanted, within: 1 - range...1 + range) : wanted
    }
    private func key(_ shift: Int) -> String { CueKernel.label("Am", shift: shift, camelot: camelot) }
    private var bend: Int { Int((12 * log2(rate)).rounded()) }

    private var caption: String {
        let bpm = SceneSound.bpm
        func tone(_ share: Int) -> String { String(format: "%.1f", bpm * (1 + Double(share) / 100)) }
        switch focus.row {
        case "Decks": return count == 4 ? "4 decks · 2 per side" : "2 decks · 1 per side"
        case "Hot cue pads": return pads ? "Hot cues A–H on every deck" : "Hidden"
        case "Load lock on playing decks": return protect ? "Loading blocked while playing" : "Loading allowed while playing"
        case "Tempo range": return "\(Int(bpm)) BPM · \(tone(-tempo))–\(tone(tempo))"
        case "Quantize to": return quantize == 4 ? "Jump grid · 1 bar" : "Jump grid · 1 beat"
        case "Beat jump": return "±\(jump) bars · Shift ±\(BeatJump.small(jump))"
        case "Hot cue quantize":
            return waits ? "Trigger on the next \(quantize == 4 ? "bar" : "beat")" : "Instant trigger · beat phase kept"
        case "Late press margin":
            return !waits ? "Requires hot cue quantize" : grace == 0 ? "0 ms · late press waits for the next \(quantize == 4 ? "bar" : "beat")" : "Instant trigger up to \(Int(grace)) ms late"
        case "Pitch engine": return "Time-stretch algorithm for master tempo"
        case "Master tempo on launch": return keyLock ? "Key lock · pitch independent of tempo" : "Varispeed · pitch follows tempo"
        case "EQ mode": return eqMode == .iso ? "Isolator · full kill per band" : eqMode == .stems ? "Vocals, music, drums · full kill per stem" : "Equalizer · −24 dB minimum per band"
        case "Filter resonance":
            let lift = FilterPeak.lift(peak)
            return lift < 0.1 ? "No resonance · flat response" : String(format: "Up to +%.0f dB at the cutoff", max(1, lift))
        case "Center mixer": return mixer ? "Between the decks" : "Hidden · wider decks"
        case "Effects": return effects ? "FX row below the mixer" : "Hidden"
        case "Headphones": return phones ? "Cue / master row · cue button per channel" : "Hidden"
        case "Crossfader": return crossfader ? "Blend between left and right decks" : "Bypassed · both sides at full level"
        case "Crossfader curve":
            let curve = CrossCurve.saved
            let middle = (20 * log10(MixKernel.cross(0, right: false, curve: curve))).rounded()
            return !crossfader ? "Requires crossfader" : curve > CrossCurve.standard ? "Fast cut · full level until close to the end" : middle < 0 ? "Long blend · −\(Int(-middle)) dB at center" : "Smooth fade · full level at center"
        case "Shape": return shape == .half ? "Half · overview and track list" : "Full, mirrored · overview and track list"
        case "Section colors": return colored ? "Waveform tinted by cue color per section" : "Low, mid and high colors throughout"
        case "16-bar guides in overview": return guides ? "Marker every 16 bars" : "Cue markers only"
        case "Starting zoom": return "\(view) around the playhead"
        default: return "Live preview · hover a setting"
        }
    }
    private var view: String {
        let beats = 36 / pow(2, Double(zoom))
        return beats < 8 ? "\(beats.formatted(.number.precision(.significantDigits(1...2)))) beats" : "\((beats / 4).formatted()) bars"
    }

    var body: some View {
        let row = focus.row, stage = stage, dim = SceneInk.dim, below = Self.below.contains(row)
        let four = count == 4 ? 1.0 : 0
        SettingsScene(label: "Picture of the decks", name: row, text: caption, height: Self.height) {
            VStack(spacing: 16) {
                ZStack {
                    DeckLanes(sound: sound, values: SceneValues(list: [four, stage == .jump ? 1 : 0, log2(stage == .jump ? Double(jump) * 8 + 24 : 36 / pow(2, Double(zoom))), colored ? 1 : 0]))
                        .opacity(stage == .landing || stage == .ruler || stage == .sections ? 0 : below ? dim : 1)
                    DeckJump(size: log2(Double(jump)), label: "\(jump) bars").opacity(stage == .jump ? 1 : 0)
                    DeckLanding(sound: sound, plan: landing).opacity(stage == .landing ? 1 : 0)
                    DeckRuler(values: SceneValues(list: [log(Double(tempo)), snap ? 1 : 0, rate, row == "Master tempo on launch" ? 1 : 0]), key: key(0), moved: key(keyLock ? 0 : bend))
                        .opacity(stage == .ruler ? 1 : 0)
                    if stage == .sections { SceneSections(sound: sound, shape: shape, on: colored) }
                }.frame(height: Self.stage)
                DeckMap(sound: sound, values: map(row, four, stage))
            }
            .animation(SceneMotion.change, value: look)
            .animation(SceneMotion.light, value: row)
        }
        .task { if sound == nil { sound = await SceneSound.load() } }
    }

    private var look: [Double] {
        [Double(count), Double(tempo), snap ? 1 : 0, Double(quantize), Double(jump), waits ? 1 : 0, grace, keyLock ? 1 : 0, mixer ? 1 : 0, effects ? 1 : 0, phones ? 1 : 0, crossfader ? 1 : 0,
         pads ? 1 : 0, protect ? 1 : 0, guides ? 1 : 0, shape == .half ? 1 : 0, Double(zoom), sound == nil ? 0 : 1, colored ? 1 : 0]
    }
    private func map(_ row: String, _ four: Double, _ stage: Stage) -> SceneValues {
        func on(_ flag: Bool) -> Double { flag ? 1 : 0 }
        func light(_ rows: String...) -> Double { row.isEmpty || row == "Decks" || rows.contains(row) ? 1 : SceneInk.dim }
        return SceneValues(list: [
            four, on(mixer), on(effects), on(crossfader), on(pads), on(protect), on(shape == .half), on(guides),
            stage == .ruler ? (rate - 1) / (Double(tempo) / 100) : 0,
            light("Tempo range", "Master tempo on launch", "Pitch engine"),
            light("Hot cue pads", "Quantize to", "Hot cue quantize", "Late press margin"),
            light("Shape", "Section colors", "16-bar guides in overview"),
            light("Load lock on playing decks"),
            light("EQ mode", "Filter resonance", "Center mixer"),
            light("Center mixer"),
            light("Center mixer", "Crossfader", "Crossfader curve"),
            light("Center mixer", "Effects"),
            row == "Load lock on playing decks" ? 1 : 0,
            light("Load lock on playing decks"),
            on(phones), light("Center mixer", "Headphones"), on(colored)
        ])
    }
    private var landing: DeckLanding.Plan {
        let margin = focus.row == "Late press margin", beat = SceneSound.beat, step = quantize == 4 ? 4.0 : 1
        let press = margin ? 0.045 / beat : 1.6
        let wait = waits ? MixKernel.hold(from: press * beat, on: 0, step: step * beat, slack: grace / 1000, end: 1e6) / beat : 0
        let entry = wait > 0 ? 0 : press + MixKernel.landing(from: press * beat, on: 0, step: step * beat) / beat
        return DeckLanding.Plan(from: margin ? -0.6 : -1, span: margin ? step + 1.6 : 9, press: press, land: press + wait, entry: entry, step: step, grace: margin && waits ? grace / 1000 / beat : 0)
    }
}

private func line(_ g: GraphicsContext, _ text: String, _ at: CGPoint, _ anchor: UnitPoint = .center, _ ink: Color = Theme.ink) {
    g.draw(Text(text).font(SceneInk.label).foregroundStyle(ink), at: at, anchor: anchor)
}

private struct DeckLanes: View, Animatable {
    let sound: SceneSound?
    var values: SceneValues
    var animatableData: SceneValues { get { values } set { values = newValue } }
    @Environment(\.displayScale) private var scale
    private static let places = [0.0, 16, -24, 40]

    var body: some View {
        Canvas { g, size in
            guard let sound, size.width > 1 else { return }
            let four = values[0], solo = values[1], span = exp2(values[2]), top = 24 * solo
            var y = top
            for n in 0..<4 {
                let share = n < 2 ? between(0.5, 0.25, four) : 0.25 * four
                let tall = (size.height - top) * (n == 0 ? between(share, 1, solo) : share * (1 - solo))
                guard tall > 1 else { continue }
                let box = CGRect(x: 0, y: y, width: size.width, height: tall)
                y += tall
                var lane = g
                lane.clip(to: Path(box))
                lane.translateBy(x: 0, y: box.minY)
                SceneLane.draw(lane, CGSize(width: size.width, height: tall - 2), sound, from: -span / 2, span: span, shift: Self.places[n], scale: scale, colored: values[3])
            }
            SceneHead.draw(g, size.width / 2, top...size.height)
        }.accessibilityHidden(true)
    }
}

private struct DeckJump: View, Animatable {
    var size: Double
    let label: String
    var animatableData: Double { get { size } set { size = newValue } }

    var body: some View {
        Canvas { g, area in
            let bars = exp2(size), gap = Double(area.width) / (bars * 8 + 24), mid = Double(area.width) / 2, far = bars * 4 * gap, near = bars / 2 * gap
            for way in [-1.0, 1] {
                g.stroke(SceneArc(from: mid + way * 5, to: mid + way * near).path(in: CGRect(x: 0, y: 15, width: area.width, height: 9)), with: .color(SceneInk.line), lineWidth: 1.5)
                g.stroke(SceneArc(from: mid + way * 5, to: mid + way * far).path(in: CGRect(x: 0, y: 8, width: area.width, height: 16)), with: .color(Theme.ink), lineWidth: 1.5)
                let text = g.resolve(Text(label).font(SceneInk.label).foregroundStyle(Theme.ink)), wide = Double(text.measure(in: area).width) + 14
                let at = mid + way * (far + near) / 2
                g.fill(Path(CGRect(x: at - wide / 2, y: 0, width: wide, height: 15)), with: .color(.black))
                g.draw(text, at: CGPoint(x: at, y: 8))
            }
        }.accessibilityHidden(true)
    }
}

private struct DeckLanding: View, Animatable {
    struct Plan: Equatable { var from, span, press, land, entry, step, grace: Double }
    let sound: SceneSound?
    var plan: Plan
    var animatableData: SceneValues {
        get { SceneValues(list: [plan.from, plan.span, plan.press, plan.land, plan.entry, plan.step, plan.grace]) }
        set { plan = Plan(from: newValue[0], span: newValue[1], press: newValue[2], land: newValue[3], entry: newValue[4], step: newValue[5], grace: newValue[6]) }
    }
    @Environment(\.displayScale) private var scale

    var body: some View {
        Canvas { g, size in
            guard let sound, size.width > 1, plan.span > 0 else { return }
            let top = 24.0, tall = size.height - top, gap = size.width / plan.span
            func x(_ beat: Double) -> Double { ((beat - plan.from) * gap * scale).rounded() / scale }
            let press = x(plan.press), land = x(plan.land)
            for (range, shift) in [(0..<max(0, min(size.width, land)), -36.0), (max(0, land)..<max(land, size.width), plan.entry - plan.land)] where range.upperBound > range.lowerBound {
                var part = g
                part.clip(to: Path(CGRect(x: range.lowerBound, y: top, width: range.upperBound - range.lowerBound, height: tall)))
                part.translateBy(x: 0, y: top)
                SceneLane.draw(part, CGSize(width: size.width, height: tall), sound, from: plan.from, span: plan.span, shift: shift, scale: scale, ticks: false)
            }
            for beat in Int(plan.from.rounded(.up))...Int((plan.from + plan.span).rounded(.down)) {
                let bar = beat % 4 == 0, bright = bar ? 0.5 : between(0.5, 0.18, (plan.step - 1) / 3)
                if plan.grace > 0, bar || plan.step < 2.5 {
                    g.fill(Path(CGRect(x: x(Double(beat)), y: top, width: plan.grace * gap, height: tall)), with: .color(.white.opacity(0.3)))
                }
                g.fill(Path(CGRect(x: x(Double(beat)), y: top, width: 1, height: tall)), with: .color(.white.opacity(bright)))
            }
            g.stroke(Path { $0.move(to: CGPoint(x: press, y: top)); $0.addLine(to: CGPoint(x: press, y: size.height)) }, with: .color(.white), style: StrokeStyle(lineWidth: 1.5, dash: [3, 3]))
            line(g, "Press", CGPoint(x: press - 6, y: 11), .trailing)
            if land - press > 14 {
                g.stroke(Path { p in
                    p.move(to: CGPoint(x: press, y: 11)); p.addLine(to: CGPoint(x: land - 5, y: 11))
                    p.move(to: CGPoint(x: land - 9, y: 7)); p.addLine(to: CGPoint(x: land - 5, y: 11)); p.addLine(to: CGPoint(x: land - 9, y: 15))
                }, with: .color(Theme.secondary), lineWidth: 1.5)
            }
            let ink = Color(cgColor: DeckPaint.blue)
            g.fill(Path(CGRect(x: land - 1, y: 19, width: 2, height: size.height - 19)), with: .color(ink))
            g.fill(Path(CGRect(x: land - 1, y: 2, width: 18, height: 18)), with: .color(ink))
            g.draw(Text("C").font(.system(size: 13, weight: .bold)).foregroundStyle(.white), at: CGPoint(x: land + 8, y: 11))
        }.accessibilityHidden(true)
    }
}

private struct DeckRuler: View, Animatable {
    var values: SceneValues
    let key, moved: String
    var animatableData: SceneValues { get { values } set { values = newValue } }

    var body: some View {
        Canvas { g, size in
            let range = exp(values[0]) / 100, snap = values[1], rate = values[2], keys = values[3], bpm = SceneSound.bpm
            let inset = 24.0, middle = Double(size.width) / 2, half = middle - inset, rail = 42.0
            func x(_ tempo: Double) -> Double { middle + (tempo / bpm - 1) / range * half }
            g.fill(Path(roundedRect: CGRect(x: inset - 12, y: rail - 7, width: 2 * half + 24, height: 14), cornerRadius: 7), with: .color(SceneInk.rail))
            for tempo in Int((bpm * (1 - range)).rounded(.up))...Int((bpm * (1 + range)).rounded(.down)) {
                let ten = tempo % 10 == 0, at = x(Double(tempo))
                g.fill(Path(CGRect(x: at - 0.5, y: rail - 7, width: 1, height: 14)), with: .color(.white.opacity(ten ? between(0.25, 0.75, snap) : 0.34 * snap)))
                if ten, abs(at - size.width / 2) > 58 {
                    line(g, "\(tempo)", CGPoint(x: at, y: rail + 20), .center, Theme.tertiary)
                }
            }
            line(g, "\(Int(bpm)) BPM", CGPoint(x: size.width / 2, y: rail + 20), .center, Theme.secondary)
            g.fill(Path(CGRect(x: middle - 1, y: rail - 10, width: 2, height: 20)), with: .color(Theme.secondary))
            let cap = x(rate * bpm), shape = CGRect(x: cap - 4.5, y: rail - 13, width: 9, height: 26)
            g.fill(Path(roundedRect: shape.insetBy(dx: -2, dy: -2), cornerRadius: 5), with: .color(.black))
            g.fill(Path(roundedRect: shape, cornerRadius: 3.5), with: .color(.white))
            let now = rate * bpm, whole = snap > 0.5
            line(g, whole ? "\(Int(now.rounded())) BPM" : String(format: "%.2f BPM", now), CGPoint(x: cap, y: rail - 28))
            line(g, "−\(Int((range * 100).rounded()))%", CGPoint(x: 12, y: rail - 28), .leading, Theme.secondary)
            line(g, "+\(Int((range * 100).rounded()))%", CGPoint(x: size.width - 12, y: rail - 28), .trailing, Theme.secondary)
            if keys > 0 {
                var part = g
                part.opacity = keys
                line(part, key, CGPoint(x: size.width / 2, y: rail - 28))
                line(part, moved, CGPoint(x: cap + 50, y: rail - 28), .leading)
            }
        }.accessibilityHidden(true)
    }
}

private struct DeckMap: View, Animatable {
    let sound: SceneSound?
    var values: SceneValues
    var animatableData: SceneValues { get { values } set { values = newValue } }
    @Environment(\.displayScale) private var scale
    private static let letters = ["A", "B", "C", "D", "E", "F", "G", "H"]

    var body: some View {
        Canvas { g, size in
            let four = values[0], mixer = values[1]
            let wide = between(18, 172, mixer), side = (size.width - wide) / 2
            for n in 0..<4 {
                let gap = 10 * four, tall = (size.height - gap) / (1 + four), left = n % 2 == 0
                let y = n < 2 ? 0 : tall + gap, height = n < 2 ? tall : size.height - tall - gap
                guard height > 4, n < 2 || four > 0 else { continue }
                var part = g
                part.opacity = n < 2 ? 1 : four
                deck(part, CGRect(x: left ? 0 : size.width - side, y: y, width: side, height: height), n + 1, left)
            }
            guard mixer > 0.02 else { return }
            var part = g
            part.opacity = mixer
            part.translateBy(x: size.width / 2 - 78, y: 0)
            center(part, CGSize(width: 156, height: size.height), four)
        }.accessibilityHidden(true)
    }

    private func deck(_ g: GraphicsContext, _ box: CGRect, _ number: Int, _ left: Bool) {
        func at(_ x: Double, _ y: Double, _ width: Double, _ height: Double) -> CGRect {
            CGRect(x: left ? box.minX + x : box.maxX - x - width, y: box.minY + y, width: width, height: height)
        }
        var fader = g
        fader.opacity *= values[9]
        fader.fill(Path(roundedRect: at(4, 0, 8, box.height), cornerRadius: 4), with: .color(SceneInk.rail))
        fader.fill(Path(CGRect(x: at(4, 0, 8, 1).minX, y: box.midY - 0.5, width: 8, height: 1)), with: .color(SceneInk.line))
        let travel = box.height / 2 - 5, cap = at(0, box.height / 2 - 2.5 + travel * (number == 1 ? values[8] : 0), 16, 5)
        fader.fill(Path(roundedRect: cap.insetBy(dx: -1, dy: -1), cornerRadius: 3), with: .color(.black))
        fader.fill(Path(roundedRect: cap, cornerRadius: 2.5), with: .color(.white))

        let pads = values[4], start = box.minX + (left ? 26 : 0), width = box.width - 26
        let buttons = between(20, 14, values[0]), gap = between(8, 5, values[0]), room = box.height - buttons - gap
        let strip = CGRect(x: start + 26, y: box.minY, width: width - 26, height: room)
        let badge = CGRect(x: start, y: box.minY, width: 17, height: 17), corner = Path(roundedRect: badge, cornerRadius: 4)
        var name = g
        name.opacity *= values[18]
        if number == 1 { name.fill(corner, with: .color(.white)) } else { name.stroke(corner, with: .color(SceneInk.line)) }
        name.draw(Text("\(number)").font(.system(size: 12.5, weight: .bold).monospacedDigit()).foregroundStyle(number == 1 ? .black : Theme.secondary), at: CGPoint(x: badge.midX, y: badge.midY))

        if let sound, strip.width > 4, room > 6 {
            for (cues, c) in [(true, 1 - values[0]), (false, values[0])] where c > 0 {
                for (shape, a) in [(WaveShape.full, 1 - values[6]), (.half, values[6])] where a > 0 {
                    for (ghosts, b) in [(false, values[7] < 1 ? 1.0 : 0), (true, values[7])] where b > 0 {
                        for (colored, d) in [(false, values[21] < 1 ? 1.0 : 0), (true, values[21])] where d > 0 {
                            let over = cues ? 0.0 : 16, box = CGRect(x: strip.minX, y: strip.minY - over, width: strip.width, height: strip.height + over)
                            guard let image = sound.strip(box.size, scale: scale, shape: shape, guides: ghosts, cues: cues, colored: colored) else { continue }
                            var part = g
                            part.opacity *= a * b * c * d * values[11]
                            part.clip(to: Path(strip))
                            part.draw(Image(decorative: image, scale: scale), in: box)
                        }
                    }
                }
            }
        }
        if number == 1 {
            let lit = max(0, (values[12] - SceneInk.dim) / (1 - SceneInk.dim)), locked = values[5]
            let at = CGPoint(x: strip.midX, y: strip.midY + 6 * (1 - values[0])), side = between(28, 22, values[0])
            let plate = Path(ellipseIn: CGRect(x: at.x - side / 2, y: at.y - side / 2, width: side, height: side))
            for (name, weight) in [("eject.fill", (1 - locked) * values[17]), ("lock.fill", locked * lit)] where weight > 0 {
                var sign = g
                sign.opacity *= weight
                sign.fill(plate, with: .color(.black))
                sign.stroke(plate, with: .color(.white), lineWidth: 1.2)
                sign.draw(Text(Image(systemName: name)).font(.system(size: side / 2.3, weight: .semibold)).foregroundStyle(Theme.ink), at: at)
            }
        }

        let row = box.maxY - buttons, play = CGRect(x: start, y: row, width: 24, height: buttons)
        var keys = g
        keys.opacity *= values[10]
        keys.fill(Path(roundedRect: play, cornerRadius: buttons / 2), with: .color(number == 1 ? .white : Color(white: 0.2)))
        keys.fill(Path { p in
            p.move(to: CGPoint(x: play.midX - 2.5, y: play.midY - 4)); p.addLine(to: CGPoint(x: play.midX + 4, y: play.midY)); p.addLine(to: CGPoint(x: play.midX - 2.5, y: play.midY + 4))
        }, with: .color(number == 1 ? .black : Theme.secondary))
        guard pads > 0 else { return }
        keys.opacity *= pads
        let step = (width - 32) / 8
        for (n, letter) in Self.letters.enumerated() {
            let pad = CGRect(x: start + 32 + Double(n) * step, y: row, width: step - 3, height: buttons), ink = sound?.pads[letter]
            keys.stroke(Path(roundedRect: pad.insetBy(dx: 0.6, dy: 0.6), cornerRadius: 3), with: .color(ink ?? SceneInk.line), lineWidth: 1.2)
            var name = keys
            name.opacity *= 1 - values[0]
            if values[0] < 1 { name.draw(Text(letter).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(ink == nil ? Theme.tertiary : Theme.ink), at: CGPoint(x: pad.midX, y: pad.midY)) }
        }
    }

    private func center(_ g: GraphicsContext, _ size: CGSize, _ four: Double) {
        let effects = values[2], cross = values[3], phones = values[19], foot = 17 * (effects + phones), tall = size.height - 16 - foot
        func strip(_ x: Double, _ flip: Bool, _ alpha: Double) {
            var part = g
            part.opacity *= alpha
            var knobs = part
            knobs.opacity *= values[13]
            let ring = min(16, (tall - 8) / 3)
            for n in 0..<3 {
                let y = Double(n) * (tall - ring) / 2, circle = CGRect(x: flip ? x + 14 : x, y: y, width: ring, height: ring)
                knobs.stroke(Path(ellipseIn: circle.insetBy(dx: 0.75, dy: 0.75)), with: .color(Color(white: 0.55)), lineWidth: 1.5)
                knobs.fill(Path(CGRect(x: circle.midX - 0.75, y: circle.minY + 2, width: 1.5, height: ring / 3)), with: .color(.white))
            }
            var fader = part
            fader.opacity *= values[14]
            let left = flip ? x : x + ring + 6
            fader.fill(Path(roundedRect: CGRect(x: left, y: 0, width: 8, height: tall), cornerRadius: 3), with: .color(SceneInk.rail))
            fader.fill(Path(roundedRect: CGRect(x: left - 3, y: 6, width: 14, height: 5), cornerRadius: 2.5), with: .color(.white))
        }
        strip(between(36, 40, four), false, 1)
        strip(between(90, 86, four), true, 1)
        if four > 0 {
            strip(4, false, four)
            strip(122, true, four)
        }
        var fade = g
        fade.opacity *= values[15] * between(0.25, 1, cross)
        let y = size.height - foot - 6
        fade.fill(Path(roundedRect: CGRect(x: 28, y: y - 3, width: 100, height: 6), cornerRadius: 3), with: .color(Color(white: 0.2)))
        fade.fill(Path(roundedRect: CGRect(x: 75, y: y - 6, width: 6, height: 12), cornerRadius: 2.5), with: .color(.white.opacity(cross)))
        if phones > 0 {
            var row = g
            row.opacity *= values[20] * phones
            let line = size.height - 6
            row.draw(Text("Cue").font(SceneInk.label).foregroundStyle(Theme.ink), at: CGPoint(x: 38, y: line))
            row.fill(Path(roundedRect: CGRect(x: 54, y: line - 3, width: 54, height: 6), cornerRadius: 3), with: .color(Color(white: 0.2)))
            row.fill(Path(roundedRect: CGRect(x: 78, y: line - 6, width: 6, height: 12), cornerRadius: 2.5), with: .color(.white))
            row.stroke(Path(ellipseIn: CGRect(x: 116, y: line - 6, width: 12, height: 12)), with: .color(Color(white: 0.55)), lineWidth: 1.5)
        }
        guard effects > 0 else { return }
        var row = g
        row.opacity *= values[16] * effects
        let line = size.height - 6 - 17 * phones
        row.draw(Text("Echo").font(SceneInk.label).foregroundStyle(Theme.ink), at: CGPoint(x: 78, y: line))
        row.stroke(Path(roundedRect: CGRect(x: 28, y: line - 6, width: 12, height: 12), cornerRadius: 3), with: .color(.white), lineWidth: 1.2)
        row.stroke(Path(ellipseIn: CGRect(x: 116, y: line - 6, width: 12, height: 12)), with: .color(Color(white: 0.55)), lineWidth: 1.5)
    }
}

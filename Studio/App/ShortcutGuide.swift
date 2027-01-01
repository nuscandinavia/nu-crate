import SwiftUI
import StudioKit

@_silgen_name("nu_studio_passage")
private func fillPassage(_ out: UnsafeMutablePointer<Float>, _ count: Int, _ rate: Double, _ beat: Double, _ drop: Double)

struct ShortcutStep: Identifiable, Equatable {
    let title: String
    let scene: Int
    let lit, codes: [String]
    let text: String
    var id: String { title }

    @MainActor private static var made: (revision: Int, bars: Int, steps: [ShortcutStep]) = (-1, 0, [])
    @MainActor static var all: [ShortcutStep] {
        let now = KeyboardPlans.shared.revision
        if made.revision != now || made.bars != BeatJump.bars { made = (now, BeatJump.bars, build()) }
        return made.steps
    }
    @MainActor private static func build() -> [ShortcutStep] {
        let far = "\(BeatJump.bars) bars", near = BeatJump.small(BeatJump.bars), seconds = !has("a4") && !has("9d")
        let pads = ["1e", "1f", "20", "54", "56"].filter(has), numbers = pads.allSatisfy { code in (1...2).allSatisfy { deck in mark(code, deck).map { Int($0) != nil } ?? true } }
        let last = pads.last.flatMap { KeyboardPlan.named["30" + $0] ?? KeyboardPlan.named["31" + $0] }?.badge ?? ""
        let loop = has("0c") ? "0c" : "a5"
        let steps = [
            ShortcutStep(title: "Play", scene: 0, lit: ["06", "07"], codes: ["06", "07", "57"],
                         text: [say(("06", "play")), has("07") ? "hold \(pair("07")) → cue preview" : "", over(["57"], ["07"], .shift) ? "⇧ → track start" : say(("57", "track start"))]
                             .filter { !$0.isEmpty }.joined(separator: " · ")),
            ShortcutStep(title: "Hot cues", scene: 1, lit: pads, codes: pads + ["21", "22", "23", "55"],
                         text: numbers ? "Number row → A–\(last)" + (over(["21", "22", "23", "55"], pads, [.shift, .command]) ? " · ⇧ ⌘ → clear" : "") : say(("1e", "hot cue A"), ("21", "clear"))),
            seconds ? ShortcutStep(title: "Jump", scene: 2, lit: ["09", "08"], codes: ["09", "08"], text: say(("09", "−5 sec"), ("08", "+5 sec")))
                : ShortcutStep(title: "Jump", scene: 2, lit: ["a4", "9d"], codes: ["a4", "9d", "a1", "9a", "08", "09"],
                               text: "±\(far)" + (over(["a1", "9a"], ["a4", "9d"], .shift) ? " · ⇧ → ±\(near)" : "")),
            ShortcutStep(title: "Loop", scene: 3, lit: [loop], codes: ["0c", "a5", "18", "19", "11", "12", "13", "14", "15"],
                         text: say((loop, "loop, exit, reloop")) + (counted(["11", "12", "13", "14", "15"]) ? " · ⌘ + number → loop length" : "")),
            ShortcutStep(title: "Memory cues", scene: 4, lit: ["3a", "39"], codes: ["3a", "39", "3b", "3f"],
                         text: say(("3a", "previous memory cue"), ("39", "next memory cue")))
        ]
        return steps.filter { $0.lit.contains(where: has) }
    }
    @MainActor static func mark(_ code: String, _ deck: Int) -> String? {
        KeyboardPlan.named[(deck == 1 ? "30" : "31") + code].map { KeyboardPlans.shared.symbols($0.keys) }
    }
    @MainActor private static func has(_ code: String) -> Bool { mark(code, 1) != nil || mark(code, 2) != nil }
    @MainActor private static func pair(_ code: String) -> String { [1, 2].compactMap { mark(code, $0) }.joined(separator: " or ") }
    @MainActor private static func say(_ parts: (String, String)...) -> String { parts.filter { has($0.0) }.map { pair($0.0) + " → " + $0.1 }.joined(separator: " · ") }
    @MainActor private static func strokes(_ codes: [String]) -> [KeyStroke] { codes.flatMap { code in ["30", "31"].compactMap { KeyboardPlan.named[$0 + code].map { KeyStroke($0.keys) } } } }
    @MainActor private static func over(_ codes: [String], _ base: [String], _ flags: NSEvent.ModifierFlags) -> Bool {
        let all = strokes(codes), under = Set(strokes(base).map(\.key))
        return !all.isEmpty && all.allSatisfy { $0.flags == flags && under.contains($0.key) }
    }
    @MainActor private static func counted(_ codes: [String]) -> Bool {
        let all = strokes(codes)
        return !all.isEmpty && all.allSatisfy { $0.flags == .command && Int($0.key) != nil }
    }
}

struct ShortcutGuide: View {
    var running = true
    @ObservedObject private var plans = KeyboardPlans.shared
    @AppStorage(BeatJump.key) private var jump = BeatJump.usual
    @State private var shown: Int
    @State private var play: Task<Void, Never>?
    @State private var lit: KeyboardUse?
    @State private var aim: Int?
    private static let length = 2.6

    init(running: Bool = true, step: Int? = nil) {
        self.running = running && step == nil
        _shown = State(initialValue: step ?? 0)
    }

    var body: some View {
        let steps = ShortcutStep.all, now = min(shown, max(0, steps.count - 1)), group = steps.indices.contains(aim ?? now) ? steps[aim ?? now].lit : []
        VStack(alignment: .leading, spacing: 14) {
            KeyboardMap(group: Set(group), lit: $lit)
            if !steps.isEmpty {
                HStack(alignment: .top, spacing: 8) {
                    ForEach(Array(steps.enumerated()), id: \.element.id) { index, item in
                        let on = now == index, done = play == nil ? on : index <= now
                        Button { show(index) } label: {
                            VStack(alignment: .leading, spacing: 8) {
                                ProfileBar(done: done, time: play == nil ? 0 : Self.length).frame(height: 2)
                                Text(item.title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(on || aim == index ? Theme.ink : Theme.tertiary)
                            }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        }.onHover { aim = $0 ? index : aim == index ? nil : aim }
                        .accessibilityLabel(item.title).accessibilityValue(item.text).accessibilityAddTraits(on ? .isSelected : [])
                    }
                }
                Text(steps[now].text).foregroundStyle(Theme.secondary)
                    .font(Theme.text(13)).lineLimit(1).minimumScaleFactor(0.85).frame(height: 18).frame(maxWidth: .infinity, alignment: .leading)
                ShortcutScene(step: steps[now].scene, code: lit?.code, bars: jump)
                    .contentShape(Rectangle()).onTapGesture(perform: replay)
                    .accessibilityElement(children: .ignore).accessibilityLabel("What the keys do").accessibilityValue(steps.map(\.text).joined(separator: " "))
            }
        }
        .onAppear { if running { replay() } }
        .onDisappear { play?.cancel(); play = nil }
        .onChange(of: plans.template) { if running { replay() } }
        .onChange(of: lit) {
            guard let lit else { return }
            stop()
            if lit.deck != nil, let index = steps.firstIndex(where: { $0.codes.contains(lit.code) }) { shown = index }
        }
    }

    private func stop() { play?.cancel(); play = nil }
    private func show(_ index: Int) { stop(); shown = index }
    private func replay() {
        stop()
        shown = 0
        play = Task {
            for index in ShortcutStep.all.indices {
                if Task.isCancelled { return }
                shown = index
                try? await Task.sleep(for: .seconds(Self.length))
            }
            if Task.isCancelled { return }
            play = nil
            shown = 0
        }
    }
}

struct KeyPair: View {
    @ObservedObject var plans = KeyboardPlans.shared
    let code: String
    var text = ""

    var body: some View {
        HStack(spacing: 3) {
            ForEach(1...2, id: \.self) { deck in if let mark = ShortcutStep.mark(code, deck) { cap(mark, deck) } }
            if !text.isEmpty { Text(text).font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.ink).padding(.leading, 3) }
        }.fixedSize()
    }
    private func cap(_ mark: String, _ deck: Int) -> some View {
        let shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
        return Text(mark).font(.system(size: 11, weight: .bold)).foregroundStyle(deck == 1 ? Color.black : Theme.ink)
            .padding(.horizontal, 5).frame(minWidth: 18).frame(height: 18)
            .background(shape.fill(deck == 1 ? Theme.ink : .black)).overlay(shape.strokeBorder(Theme.ink, lineWidth: 1.25))
    }
}

private struct JumpArc: Shape {
    let from, to: CGFloat
    func path(in area: CGRect) -> Path {
        Path { p in
            p.move(to: CGPoint(x: from, y: area.maxY))
            p.addCurve(to: CGPoint(x: to, y: area.maxY), control1: CGPoint(x: from, y: area.minY - area.height * 0.2), control2: CGPoint(x: to, y: area.minY - area.height * 0.2))
        }
    }
}

struct ShortcutScene: View {
    let step: Int
    var code: String?
    var bars = BeatJump.usual
    @Environment(\.displayScale) private var scale
    @State private var on = false
    @State private var size = 1.0
    static let top: CGFloat = 40, tall: CGFloat = 78, count = 16.0
    private static let bar = 1.6, cues: [(String, Double, String)] = [("A", 2, "1e"), ("B", 5, "1f"), ("C", 8, "20"), ("D", 11, "54"), ("E", 14, "56")]
    @MainActor private static var made: (width: CGFloat, scale: CGFloat, image: CGImage)?

    private static let bands: WaveBands = {
        let rate = 11_025.0, beat = bar / 4
        var pcm = [Float](repeating: 0, count: Int(rate * bar * count))
        fillPassage(&pcm, pcm.count, rate, beat, 2 * bar)
        return WaveBands.build(pcm, rate) ?? WaveBands()
    }()
    private static func wave(_ width: CGFloat, _ scale: CGFloat) -> CGImage? {
        if let made, made.width == width, made.scale == scale { return made.image }
        guard let image = DeckPaint.image(bands: bands, axis: WaveAxis(start: 0, span: count * bar, width: width), height: tall, pixels: scale,
                                          version: StudioGrid(bpm: 240 / bar, origin: 0, cues: []), overview: true) else { return nil }
        made = (width, scale, image)
        return image
    }

    var body: some View {
        GeometryReader { area in
            let w = area.size.width
            let x: (Double) -> CGFloat = { w * CGFloat($0 / Self.count) }
            ZStack(alignment: .topLeading) {
                if let wave = Self.wave(w, scale) { Image(decorative: wave, scale: scale).opacity(0.55).offset(y: Self.top) }
                Path { p in for n in stride(from: 2.0, to: Self.count, by: 2) { p.addRect(CGRect(x: x(n), y: Self.top + 16, width: 0.5, height: Self.tall - 16)) } }.fill(.white.opacity(0.35))
                switch step {
                case 0: transport(x)
                case 1: hot(x)
                case 2: jumps(x)
                case 3: loop(x)
                default: memory(x)
                }
            }
        }
        .frame(height: Self.top + Self.tall).clipped()
        .onAppear(perform: run)
        .onChange(of: step) { run() }
    }

    private func run() {
        var still = Transaction()
        still.disablesAnimations = true
        withTransaction(still) { on = false; size = 1 }
        DispatchQueue.main.async {
            withAnimation(step == 0 ? .linear(duration: 2.1) : .easeInOut(duration: 0.7)) { on = true }
            guard step == 3 else { return }
            for (n, value) in [2.0, 0.5, 1].enumerated() { withAnimation(.easeInOut(duration: 0.3).delay(0.9 + 0.5 * Double(n))) { size = value } }
        }
    }
    private func strong(_ codes: String...) -> Double { code == nil || codes.contains(code!) ? 1 : 0.35 }
    private func label(_ code: String, _ text: String, _ x: CGFloat, _ y: CGFloat = 12) -> some View { KeyPair(code: code, text: text).position(x: x, y: y) }
    private func head(_ x: CGFloat) -> some View {
        Rectangle().fill(Theme.ink).frame(width: 2, height: Self.tall - 4).overlay { Rectangle().stroke(.black, lineWidth: 1) }.position(x: x, y: Self.top + Self.tall / 2 + 2)
    }

    @ViewBuilder private func transport(_ x: @escaping (Double) -> CGFloat) -> some View {
        let at = on ? x(11) : x(3)
        Group {
            Path { p in p.addLines([CGPoint(x: -7, y: 0), CGPoint(x: 7, y: 0), CGPoint(x: 0, y: -11)]); p.closeSubpath() }.fill(Theme.ink).offset(x: x(3), y: Self.top + Self.tall)
            label("07", "Cue", x(3))
        }.opacity(strong("07"))
        Group { head(at); label("06", "Play", at + (on ? 0 : x(2.4))) }.opacity(strong("06"))
    }
    @ViewBuilder private func hot(_ x: @escaping (Double) -> CGFloat) -> some View {
        ForEach(Array(Self.cues.enumerated()), id: \.offset) { index, cue in
            let blue = Color(cgColor: DeckPaint.blue)
            ZStack(alignment: .topLeading) {
                label(cue.2, "", x(cue.1))
                Rectangle().fill(blue).frame(width: 2, height: Self.tall - 14).position(x: x(cue.1), y: Self.top + 14 + (Self.tall - 14) / 2)
                Text(cue.0).font(.system(size: 11, weight: .bold)).foregroundStyle(.black).frame(width: 15, height: 15).background(blue).position(x: x(cue.1), y: Self.top + 7)
            }
            .opacity(on ? strong(cue.2) : 0).offset(y: on ? 0 : -6).animation(.easeOut(duration: 0.3).delay(0.22 * Double(index)), value: on)
        }
    }
    @ViewBuilder private func arcs(_ x: @escaping (Double) -> CGFloat, _ reach: Double, _ back: String, _ forward: String) -> some View {
        ForEach([-1.0, 1], id: \.self) { way in
            let code = way < 0 ? back : forward, end = x(8 + way * reach)
            Group {
                JumpArc(from: x(8), to: end).trim(from: 0, to: on ? 1 : 0).stroke(Theme.ink, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                    .frame(height: 26).offset(y: Self.top - 12)
                Path { p in p.move(to: CGPoint(x: -4, y: -5)); p.addLine(to: .zero); p.addLine(to: CGPoint(x: 4, y: -5)) }.stroke(Theme.ink, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
                    .offset(x: end, y: Self.top + 14).opacity(on ? 1 : 0).animation(.easeOut(duration: 0.15).delay(on ? 0.6 : 0), value: on)
            }.opacity(strong(code))
        }
    }
    @ViewBuilder private func jumps(_ x: @escaping (Double) -> CGFloat) -> some View {
        let seconds = ["30a4", "31a4", "309d", "319d"].allSatisfy { KeyboardPlan.named[$0] == nil }
        let (back, forward) = seconds ? ("09", "08") : ("a4", "9d"), reach = seconds ? 3 : Double(min(max(2, bars), 6)), size = seconds ? "5 s" : "\(bars) bars"
        head(x(8))
        arcs(x, reach, back, forward)
        label(back, "−\(size)", x(8 - reach / 2)).opacity(strong(back))
        label(forward, "+\(size)", x(8 + reach / 2)).opacity(strong(forward))
    }
    @ViewBuilder private func loop(_ x: @escaping (Double) -> CGFloat) -> some View {
        let wide = x(3) * (on ? size : 0.02), shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
        shape.fill(.white.opacity(0.18)).overlay(shape.strokeBorder(Theme.ink, lineWidth: 1.5)).frame(width: wide, height: Self.tall - 16).position(x: x(5) + wide / 2, y: Self.top + 16 + (Self.tall - 16) / 2)
        HStack(spacing: 18) {
            KeyPair(code: ShortcutStep.mark("0c", 1) ?? ShortcutStep.mark("0c", 2) == nil ? "a5" : "0c", text: "Loop").opacity(strong("0c", "a5"))
            KeyPair(code: "18", text: "½×").opacity(strong("18"))
            KeyPair(code: "19", text: "2×").opacity(strong("19"))
        }.position(x: x(8), y: 12)
    }
    @ViewBuilder private func memory(_ x: @escaping (Double) -> CGFloat) -> some View {
        let ink = Color(cgColor: DeckPaint.memoryBlue)
        ForEach([1.0, 5, 11, 15], id: \.self) { at in
            Path { p in
                p.addRect(CGRect(x: -1, y: 0, width: 2, height: Self.tall - 16))
                p.addLines([CGPoint(x: -7, y: 0), CGPoint(x: 7, y: 0), CGPoint(x: 0, y: 10)])
            }.fill(ink).offset(x: x(at), y: Self.top + 16)
        }
        head(x(8))
        arcs(x, 3, "3a", "39")
        label("3a", "Before", x(6.5)).opacity(strong("3a"))
        label("39", "After", x(9.7)).opacity(strong("39"))
    }
}

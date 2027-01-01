import SwiftUI
import StudioKit

@_silgen_name("nu_studio_passage")
private func fillPassage(_ out: UnsafeMutablePointer<Float>, _ count: Int, _ rate: Double, _ beat: Double, _ drop: Double)

@MainActor final class GridStage: ObservableObject {
    static let shared = GridStage()
    static let key = "studio.guide.grid"
    @Published private(set) var began = Date()
    @Published private(set) var deck = 1
    private(set) var open = false
    private var home = 0

    static func wanted(_ deck: Deck) -> Bool {
        deck.gridded && !deck.varies && !UserDefaults.standard.bool(forKey: key)
    }
    func start(_ number: Int) {
        (open, home, deck, began) = (true, number, number, Date())
    }
    func close() {
        open = false
        UserDefaults.standard.set(true, forKey: Self.key)
    }
    func leave(_ number: Int) {
        if open, home == number { close() }
    }
    func go(_ step: Int) { began = Date().addingTimeInterval(-GridShow.steps[step]) }
    func press(_ number: Int) {
        deck = number
        began = Date().addingTimeInterval(-GridShow.press)
    }
    func time(_ now: Date) -> Double { max(0, now.timeIntervalSince(began)).truncatingRemainder(dividingBy: GridShow.length) }
}

struct GridShow {
    static let beat = 60 / 174.0, length = beat * 12, steps = [0, beat * 2, beat * 6], press = beat * 7, off = 0.08
    let t: Double

    var step: Int { Self.steps.lastIndex { t >= $0 } ?? 0 }
    var drag: Double { min(1, max(0, (t - Self.beat * 2.5) / (Self.beat * 2.5))) }
    var down: Bool { t >= Self.press && t < Self.press + Self.beat }
    var set: Bool { t >= Self.press }
    func shift(_ turn: Double) -> Double { min(1, max(0, (t - Self.press - 0.06 * turn) / 0.1)) }
    func share(_ step: Int) -> Double {
        let from = Self.steps[step], to = step + 1 < Self.steps.count ? Self.steps[step + 1] : Self.length
        return min(1, max(0, (t - from) / (to - from)))
    }
}

struct GridGuide: View {
    let number: Int
    var still: Double?
    let done: () -> Void
    @ObservedObject private var stage = GridStage.shared
    @ObservedObject private var plans = KeyboardPlans.shared
    static let titles = ["Grid off", "Find the kick", "Set the beat"]
    static let wide: CGFloat = 500

    private func spoken(_ step: Int, _ mark: String) -> String {
        switch step {
        case 0: "The grid misses the kick, so every cue on it is off by the same amount."
        case 1: "Pause and drag the waveform until the kick is right under the playhead."
        default: (mark.isEmpty ? "Click Set here." : "Press \(mark) or click Set here.") + " The grid moves, and every cue moves with it."
        }
    }

    var body: some View {
        let deck = still == nil ? stage.deck : number, mark = plans.mark("grid.set", deck)
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Fix beatgrid").font(StudioInk.title(16)).accessibilityAddTraits(.isHeader)
                Spacer()
                Button("Got it", action: done).buttonStyle(PanelButton(inset: 16, filled: true))
            }
            TimelineView(.animation(minimumInterval: nil, paused: still != nil)) { time in
                let show = GridShow(t: still ?? stage.time(time.date))
                VStack(alignment: .leading, spacing: 12) {
                    steps(show, mark)
                    GridPicture(show: show)
                    keys(show, deck).padding(.top, 2)
                }
            }
        }
        .onAppear { if still == nil { stage.start(number) } }
        .onDisappear { if still == nil { stage.close() } }
        .accessibilityElement(children: .contain)
    }

    private func steps(_ show: GridShow, _ mark: String) -> some View {
        HStack(spacing: 8) {
            ForEach(Self.titles.indices, id: \.self) { step in
                Button { stage.go(step) } label: {
                    VStack(alignment: .leading, spacing: 7) {
                        Rectangle().fill(.white.opacity(0.22)).frame(height: 2)
                            .overlay(alignment: .leading) { GeometryReader { area in Rectangle().fill(StudioInk.ink).frame(width: area.size.width * show.share(step)) } }
                        Text(Self.titles[step]).font(.system(size: 12.5, weight: .medium)).foregroundStyle(show.step == step ? StudioInk.ink : StudioInk.quiet)
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityLabel(Self.titles[step]).accessibilityValue(spoken(step, mark))
            }
        }
    }

    private func keys(_ show: GridShow, _ deck: Int) -> some View {
        let sides = [deck > 2 ? 3 : 1, deck > 2 ? 4 : 2], shown = sides.allSatisfy { GridKeys.place($0) != nil }
        return HStack(alignment: .center, spacing: 20) {
            if shown { GridKeys(number: sides[0], down: show.down && deck == sides[0], revision: plans.revision).equatable() }
            Button("Set here") { stage.press(deck) }.buttonStyle(PanelButton(filled: show.down)).fixedSize()
                .frame(maxWidth: shown ? nil : .infinity)
            if shown { GridKeys(number: sides[1], down: show.down && deck == sides[1], revision: plans.revision).equatable() }
        }
    }
}

private struct GridPicture: View {
    let show: GridShow
    @Environment(\.displayScale) private var pixels
    private static let tall: CGFloat = 88, low: CGFloat = 44, gap: CGFloat = 8
    private static let beat = GridShow.beat, scale = 270.0, drop = 1.2
    private static let others: [(name: String, at: Double, turn: Double)] = [("A", 4, 2), ("B", 8, 1), ("", 12, 1), ("D", 16, 1), ("E", 0, 2)]
    private static let bands: WaveBands = {
        let rate = 22_050.0
        var sound = [Float](repeating: 0, count: Int(rate * (drop + beat * 18)))
        fillPassage(&sound, sound.count, rate, beat, drop)
        return WaveBands.build(sound, rate) ?? WaveBands()
    }()
    @MainActor private static var made = [String: CGImage]()

    @MainActor private static func wave(_ from: Double, _ width: CGFloat, _ height: CGFloat, _ pixels: CGFloat) -> CGImage? {
        let name = "\(from) \(width) \(height) \(pixels)"
        if let known = made[name] { return known }
        let axis = WaveAxis(start: from, span: width / scale, width: width)
        let image = DeckPaint.image(bands: bands, axis: axis, height: height, pixels: pixels, version: StudioGrid(bpm: 174, origin: 0, cues: [], missingMap: true), overview: false)
        made[name] = image
        return image
    }

    var body: some View {
        VStack(spacing: Self.gap) {
            Canvas { g, size in main(&g, size) }.frame(height: Self.tall)
            HStack(spacing: Self.gap) {
                ForEach(Self.others, id: \.name) { cue in Canvas { g, size in strip(&g, size, cue) }.frame(height: Self.low) }
            }
        }
        .accessibilityElement(children: .ignore).accessibilityAddTraits(.isImage)
        .accessibilityLabel("Example waveform with the grid, hot cues A to E and a memory cue").accessibilityValue(GridGuide.titles[show.step])
    }

    private func line(_ g: inout GraphicsContext, _ x: CGFloat, _ from: CGFloat, _ to: CGFloat, _ color: Color, _ width: CGFloat = 1) {
        g.fill(Path(CGRect(x: x - width / 2 - 1, y: from, width: width + 2, height: to - from)), with: .color(.black.opacity(0.75)))
        g.fill(Path(CGRect(x: x - width / 2, y: from, width: width, height: to - from)), with: .color(color))
    }
    private func trace(_ g: inout GraphicsContext, _ from: CGFloat, _ to: CGFloat, _ size: CGSize) {
        guard show.set, abs(to - from) > 1 else { return }
        var path = Path()
        path.move(to: CGPoint(x: from, y: 0))
        path.addLine(to: CGPoint(x: from, y: size.height))
        g.stroke(path, with: .color(.white.opacity(0.55)), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
        g.fill(Path(CGRect(x: from, y: 0, width: to - from, height: size.height)), with: .color(.white.opacity(0.14)))
        guard to - from > 14 else { return }
        let y = size.height - 15, end = to - 7
        var arrow = Path()
        arrow.move(to: CGPoint(x: from + 5, y: y))
        arrow.addLine(to: CGPoint(x: end, y: y))
        arrow.addLines([CGPoint(x: end - 3.5, y: y - 3.5), CGPoint(x: end, y: y), CGPoint(x: end - 3.5, y: y + 3.5)])
        g.stroke(arrow, with: .color(.white), style: StrokeStyle(lineWidth: 1.25, lineCap: .round, lineJoin: .round))
    }
    private func flag(_ g: inout GraphicsContext, _ name: String, _ x: CGFloat, _ size: CGSize, _ side: CGFloat) {
        let ink = Color(cgColor: name.isEmpty ? DeckPaint.memoryBlue : DeckPaint.blue)
        line(&g, x, 0, size.height, ink, 2)
        if name.isEmpty {
            for (top, way) in [(CGFloat(0), CGFloat(1)), (size.height, -1)] {
                var path = Path()
                path.addLines([CGPoint(x: x - 6, y: top), CGPoint(x: x + 6, y: top), CGPoint(x: x, y: top + 9 * way)])
                path.closeSubpath()
                g.stroke(path, with: .color(.black), lineWidth: 2)
                g.fill(path, with: .color(ink))
            }
            return
        }
        let box = CGRect(x: x - side / 2, y: 0, width: side, height: side)
        g.fill(Path(box.insetBy(dx: -1, dy: 0)), with: .color(.black))
        g.fill(Path(box), with: .color(ink))
        g.draw(Text(name).font(.system(size: side * 0.78, weight: .bold)).foregroundColor(.black), at: CGPoint(x: box.midX, y: box.midY))
    }

    private func main(_ g: inout GraphicsContext, _ size: CGSize) {
        let far = GridShow.off * Self.scale, mid = size.width / 2, kick = mid + far * (1 - show.drag)
        if let wave = Self.wave(Self.drop - (mid + far) / Self.scale, size.width + far, size.height, pixels) {
            g.draw(Image(decorative: wave, scale: pixels), at: CGPoint(x: kick - mid - far, y: 0), anchor: .topLeading)
        }
        let was = kick - far, now = was + far * show.shift(0)
        trace(&g, was, now, size)
        for n in -3...3 where n != 0 {
            let x = now + Double(n) * Self.beat * Self.scale
            line(&g, x, 0, size.height, .white.opacity(0.42), 1)
        }
        flag(&g, "C", now, size, 17)
        for (index, bar) in DeckPaint.head(mid, height: size.height, overview: false).prefix(2).enumerated() {
            g.fill(Path(CGRect(x: bar.minX, y: 19, width: bar.width, height: size.height - 19)), with: .color(index == 0 ? .black.opacity(0.86) : .white))
        }
        g.fill(Path(CGRect(x: mid - 4.5, y: size.height - 3, width: 9, height: 3)), with: .color(.white))
    }
    private func strip(_ g: inout GraphicsContext, _ size: CGSize, _ cue: (name: String, at: Double, turn: Double)) {
        let far = GridShow.off * Self.scale, kick = size.width / 2 + far / 2
        if let wave = Self.wave(Self.drop + cue.at * Self.beat - kick / Self.scale, size.width, size.height, pixels) {
            g.draw(Image(decorative: wave, scale: pixels), at: .zero, anchor: .topLeading)
        }
        let was = kick - far, now = was + far * show.shift(cue.turn)
        trace(&g, was, now, size)
        flag(&g, cue.name, now, size, 14)
    }
}

private struct GridKeys: View, Equatable {
    let number: Int
    let down: Bool
    let revision: Int
    private static let tall: CGFloat = 17, gap: CGFloat = 3

    nonisolated static func == (a: Self, b: Self) -> Bool { a.number == b.number && a.down == b.down && a.revision == b.revision }

    @MainActor static func place(_ number: Int) -> (stroke: KeyStroke, side: Int, row: Int)? {
        let plans = KeyboardPlans.shared
        guard let at = plans.at("grid.set.\(number)"), let key = plans.live(at).first else { return nil }
        let stroke = KeyStroke(key), side = (number - 1) % 2
        return KeyboardPlan.rows.indices.first { KeyboardPlan.row($0, side).contains(stroke.key) }.map { (stroke, side, $0) }
    }

    var body: some View {
        let plans = KeyboardPlans.shared, place = Self.place(number), side = (number - 1) % 2, slim = KeyboardPlan.slim, flags = place?.stroke.flags ?? []
        VStack(spacing: 6) {
            HStack(spacing: 6) {
                if side == 1 { Spacer(minLength: 0) } else { DeckTile(deck: number, size: 15) }
                Text("Deck \(number)").font(.system(size: 12, weight: .medium)).foregroundStyle(StudioInk.second)
                if side == 0 { Spacer(minLength: 0) } else { DeckTile(deck: number, size: 15) }
            }.frame(height: 16)
            Canvas { g, size in
                for row in 0...4 {
                    let keys = row < 4 ? KeyboardPlan.row(row, side) : side == 0 ? ["⇧", "⌃", "⌥", "⌘", "spacebar"] : ["cursor left", "cursor right", "⌘", "⌥", "⇧"]
                    let parts = keys.map { slim.contains($0) ? 0.62 : $0 == "spacebar" ? 2 : 1 }
                    let unit = (size.width - Self.gap * CGFloat(keys.count - 1)) / parts.reduce(0, +)
                    var x: CGFloat = 0
                    for (key, part) in zip(keys, parts) {
                        let box = CGRect(x: x, y: CGFloat(row) * (Self.tall + Self.gap), width: unit * part, height: Self.tall), middle = CGPoint(x: box.midX, y: box.midY)
                        let own = place?.row == row && place?.stroke.key == key, thumb = "⇧⌃⌥⌘".contains(key), held = thumb && holds(flags, key)
                        let act = KeyboardPlan.uses[KeyboardPlan.slot(key, flags)].map { $0.deck == nil ? "" : plans.commands[$0.command].act } ?? "", letter = KeyIcon.letter(act)
                        let words = thumb ? Text(key).font(.system(size: 9.5, weight: .semibold)) : letter.map { Text($0).font(.system(size: 8.5, weight: .bold)) }, icon = words == nil ? KeyIcon.image(act, 8.5) : nil
                        let shape = Path(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 4, style: .continuous)
                        if own && down || held { g.fill(shape, with: .color(.white)) }
                        g.stroke(shape, with: .color(.white.opacity(own || held ? 1 : words == nil && icon == nil ? 0.1 : 0.24)), lineWidth: own ? 1.5 : 1)
                        if own {
                            g.draw(Text(plans.cap(key)).font(.system(size: 11.5, weight: .bold)).foregroundColor(down ? .black : .white), at: middle)
                        } else if let words {
                            if letter != nil { g.fill(Path(CGRect(x: middle.x - 5.5, y: middle.y - 5.5, width: 11, height: 11)), with: .color(StudioInk.quiet)) }
                            g.draw(words.foregroundColor(held || letter != nil ? .black : StudioInk.quiet), at: middle)
                        } else if let icon {
                            var drawn = g.resolve(Image(nsImage: icon).renderingMode(.template))
                            drawn.shading = .color(StudioInk.quiet)
                            g.draw(drawn, at: middle)
                        }
                        if KeyboardPlan.home.contains(key) {
                            g.fill(Path(roundedRect: CGRect(x: middle.x - 2.5, y: box.maxY - 3, width: 5, height: 1), cornerRadius: 0.5), with: .color(own && down ? .black : StudioInk.quiet))
                        }
                        x += unit * part + Self.gap
                    }
                }
            }.frame(height: 5 * Self.tall + 4 * Self.gap)
        }
        .accessibilityElement(children: .ignore).accessibilityLabel("Deck \(number)").accessibilityValue(plans.mark("grid.set", number))
    }
    private func holds(_ flags: NSEvent.ModifierFlags, _ key: String) -> Bool {
        ["⇧": NSEvent.ModifierFlags.shift, "⌃": .control, "⌥": .option, "⌘": .command][key].map(flags.contains) == true
    }
}

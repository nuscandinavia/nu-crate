import SwiftUI

struct SceneSections: View {
    enum Ink: Int { case bands, cues, white }
    let sound: SceneSound?
    let shape: WaveShape
    let on: Bool
    @State private var from = Date()
    @State private var turned = false
    @Environment(\.displayScale) private var scale
    private static let pass = 5.0, loop = 16.0, back = 2.5, trail = 1.1

    var body: some View {
        TimelineView(.animation(paused: !on && !turned)) { now in
            Canvas { g, size in draw(g, size, now.date.timeIntervalSince(from) / SceneSound.beat) }
        }
        .onChange(of: on) { (from, turned) = (Date(), true) }
        .task(id: on) {
            guard !on, turned else { return }
            try? await Task.sleep(for: .seconds((Self.back + 1) * SceneSound.beat))
            if !Task.isCancelled { turned = false }
        }
        .accessibilityHidden(true)
    }

    private func draw(_ g: GraphicsContext, _ size: CGSize, _ beat: Double) {
        guard let sound, size.width > 1 else { return }
        let first = !on || beat < Self.loop, at = on ? beat.truncatingRemainder(dividingBy: Self.loop) / Self.pass : beat / Self.back
        let speed = size.width / (on ? Self.pass : Self.back), front = !on && !turned ? 2 * size.width : at * size.width
        func show(_ ink: Ink, _ area: ClosedRange<Double>, _ part: GraphicsContext) {
            guard area.upperBound > area.lowerBound, let image = sound.sweep(size, scale: scale, shape: shape, ink: ink) else { return }
            var part = part
            part.clip(to: Path(CGRect(x: area.lowerBound, y: 0, width: area.upperBound - area.lowerBound, height: size.height)))
            part.draw(Image(decorative: image, scale: scale), in: CGRect(origin: .zero, size: size))
        }
        let edge = min(size.width, max(0, front))
        show(on ? .cues : .bands, 0...edge, g)
        show(first ? (on ? .bands : .cues) : .cues, edge...size.width, g)
        let tail = Self.trail * speed, reach = 4 * tail
        if front - reach < size.width {
            g.drawLayer { layer in
                show(.white, max(0, front - reach)...max(0, edge), layer)
                layer.blendMode = .destinationIn
                let stops = (0...10).map { n -> Gradient.Stop in
                    let place = Double(n) / 10, light: Double = n == 0 ? 0 : 0.9 * exp(-(1 - place) * reach / tail)
                    return Gradient.Stop(color: .black.opacity(light), location: place)
                }
                layer.fill(Path(CGRect(origin: .zero, size: size)), with: .linearGradient(Gradient(stops: stops), startPoint: CGPoint(x: front - reach, y: 0), endPoint: CGPoint(x: front, y: 0)))
            }
        }
        let axis = WaveAxis(start: 0, span: sound.long, width: size.width), side = DeckPaint.badge(size.height, overview: true), standing = shape == .half
        func ink(_ cue: StudioGrid.Cue, _ x: Double) -> Color {
            let since = (front - x) / speed, white: Double = since < 0 ? 0 : 0.9 * exp(-since / 0.8)
            let part = (cue.ink.components ?? []).map { between(Double($0), 1, white) }
            return part.count < 3 ? .white : Color(red: part[0], green: part[1], blue: part[2])
        }
        let grid = StudioGrid(bpm: SceneSound.bpm, origin: 0, cues: sound.marks)
        for cue in grid.memory {
            let x = axis.x(cue.at), wide = standing ? 13 : side, top = standing ? 3 : side + 5, tall = standing ? 12 : side * DeckPaint.markerRatio
            var mark = Path()
            mark.addLines([CGPoint(x: x - wide / 2, y: top), CGPoint(x: x + wide / 2, y: top), CGPoint(x: x, y: top + tall)])
            mark.closeSubpath()
            g.stroke(mark, with: .color(.black), lineWidth: 2)
            g.fill(mark, with: .color(ink(cue, x)))
        }
        for (cue, x, center) in grid.flags(axis: axis, side: side, overview: true, standing: standing) {
            let badge = CGRect(x: center - side / 2, y: 1, width: side, height: side)
            g.fill(Path(badge.insetBy(dx: -1, dy: 0)), with: .color(.black))
            g.fill(Path(badge), with: .color(ink(cue, x)))
            g.draw(Text(cue.slot).font(.system(size: 11, weight: .bold)).foregroundStyle(.black), at: CGPoint(x: badge.midX, y: badge.midY))
        }
    }
}

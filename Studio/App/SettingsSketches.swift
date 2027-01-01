import SwiftUI
import StudioKit

enum BandCurve {
    static let low = 20.0, high = 20_000.0, top = 4.0, floor = -46.0

    static func decibels(_ mode: EQMode, at hertz: Double) -> Double {
        switch mode {
        case .iso, .stems:
            let r = pow(hertz / 250, 4)
            return 20 * log10(max(1e-6, r / (1 + r)))
        case .eq:
            let a = pow(10, -24.0 / 40), rate = 44_100.0, at = 2 * Double.pi * 180 / rate, w = 2 * Double.pi * hertz / rate
            let wave = cos(at), slope = sin(at) / 2 * 2.0.squareRoot(), root = 2 * a.squareRoot() * slope
            let b = [a * ((a + 1) - (a - 1) * wave + root), 2 * a * ((a - 1) - (a + 1) * wave), a * ((a + 1) - (a - 1) * wave - root)]
            let d = [(a + 1) + (a - 1) * wave + root, -2 * ((a - 1) + (a + 1) * wave), (a + 1) + (a - 1) * wave - root]
            func size(_ c: [Double]) -> Double {
                let real = c[0] + c[1] * cos(w) + c[2] * cos(2 * w), other = c[1] * sin(w) + c[2] * sin(2 * w)
                return real * real + other * other
            }
            return 10 * log10(size(b) / size(d))
        }
    }
}

struct BandSketch: View {
    let mode: EQMode

    var body: some View {
        Canvas { g, size in
            let inset = 14.0, wide = size.width - 2 * inset
            func y(_ db: Double) -> Double { 6 + (BandCurve.top - db) / (BandCurve.top - BandCurve.floor) * (size.height - 6) }
            func hertz(_ x: Double) -> Double { BandCurve.low * pow(BandCurve.high / BandCurve.low, x) }
            g.fill(Path(CGRect(x: inset, y: y(0), width: wide, height: 1)), with: .color(Color(white: 0.3)))
            let points = (0...120).map { n -> CGPoint in
                let part = Double(n) / 120
                return CGPoint(x: inset + part * wide, y: min(size.height + 4, y(BandCurve.decibels(mode, at: hertz(part)))))
            }
            var under = Path()
            under.addLines([CGPoint(x: inset, y: size.height + 4)] + points + [CGPoint(x: inset + wide, y: size.height + 4)])
            under.closeSubpath()
            g.fill(under, with: .color(.white.opacity(0.14)))
            var curve = Path()
            curve.addLines(points)
            g.stroke(curve, with: .color(Theme.ink), style: StrokeStyle(lineWidth: 1.8, lineJoin: .round))
        }.accessibilityHidden(true)
    }
}

struct BandChoice: View {
    @AppStorage(EQMode.key) private var mode = EQMode.standard

    var body: some View {
        SceneCards(label: "EQ mode", values: EQMode.choices, value: $mode, height: 34, title: { $0.rawValue }, note: { $0 == .stems ? "Vocals, music, drums" : $0 == .iso ? "Full kill" : "−24 dB min" }) {
            if $0 == .stems { StemKnobSketch() } else { BandSketch(mode: $0) }
        }.frame(width: EQMode.choices.count == 3 ? 410 : 232)
    }
}

struct KeyWheel: View {
    let master: String
    let loaded: Bool
    @ObservedObject private var focus = SceneFocus.shared
    @AppStorage("studio.keyHighlights") private var highlights = true
    @AppStorage("studio.showRelative") private var relative = true
    @AppStorage("studio.showAdjacent") private var adjacent = true
    @AppStorage(CueKernel.notation) private var camelot = true

    static func shown(_ relation: Int, _ highlights: Bool, _ relative: Bool, _ adjacent: Bool) -> Bool {
        highlights && (relation == 1 || relation == 2 && relative || relation == 3 && adjacent)
    }
    private var spoken: String {
        let keys = (1...12).flatMap { ["\($0)A", "\($0)B"] }.filter { Self.shown(CueKernel.relation($0, master: master), highlights, relative, adjacent) }
        return "Master " + CueKernel.label(master, camelot: camelot) + ". " + (keys.isEmpty ? "No keys light up" : keys.map { CueKernel.label($0, camelot: camelot) }.joined(separator: ", ") + " light up")
    }

    var body: some View {
        let lit = highlights && relative ? 1.0 : 0, near = highlights && adjacent ? 1.0 : 0
        KeyRings(master: master, loaded: loaded, camelot: camelot, values: SceneValues(list: [
            highlights ? 1 : 0, lit * (focus.row == "Neighboring keys" ? SceneInk.dim : 1), near * (focus.row == "Relative major and minor" ? SceneInk.dim : 1)
        ]))
        .animation(SceneMotion.change, value: [highlights, relative, adjacent]).animation(SceneMotion.light, value: focus.row)
        .accessibilityElement().accessibilityLabel("Key wheel").accessibilityValue(spoken).accessibilityAddTraits(.isImage).textCase(nil)
    }
}

private struct KeyRings: View, Animatable {
    let master: String
    let loaded, camelot: Bool
    var values: SceneValues
    var animatableData: SceneValues { get { values } set { values = newValue } }

    var body: some View {
        Canvas { g, size in
            let mid = CGPoint(x: size.width / 2, y: size.height / 2), edge = Double(min(size.width, size.height)) / 2 - 1
            let rings = [("B", edge - 27, edge), ("A", edge - 57, edge - 27)]
            for (letter, inner, outer) in rings {
                for n in 1...12 { cell(g, "\(n)\(letter)", mid, Double(n) * 30 - 90, inner, outer) }
            }
            g.draw(Text(loaded ? "MASTER" : "EXAMPLE").font(Theme.text(12.5)).foregroundStyle(Theme.secondary), at: CGPoint(x: mid.x, y: mid.y - 9))
            g.draw(Text(CueKernel.label(master, camelot: camelot)).font(Theme.text(15, .semibold)).foregroundStyle(Theme.ink), at: CGPoint(x: mid.x, y: mid.y + 8))
        }
    }
    private func cell(_ g: GraphicsContext, _ key: String, _ mid: CGPoint, _ turn: Double, _ inner: Double, _ outer: Double) {
        let relation = CueKernel.relation(key, master: master), same = relation == 1
        let weight = (1...3).contains(relation) ? values[relation - 1] : 0
        let shape = Path { p in
            p.addArc(center: mid, radius: outer - 1.5, startAngle: .degrees(turn - 14), endAngle: .degrees(turn + 14), clockwise: false)
            p.addArc(center: mid, radius: inner + 1.5, startAngle: .degrees(turn + 13), endAngle: .degrees(turn - 13), clockwise: true)
            p.closeSubpath()
        }
        g.fill(shape, with: .color(Color(white: same ? between(0.07, 0.96, weight) : 0.07)))
        if !same, weight > 0 { g.stroke(shape, with: .color(.white.opacity(0.85 * weight)), lineWidth: 1.5) }
        let far = (outer + inner) / 2, angle = turn * .pi / 180
        let ink = same && weight > 0.5 ? Color.black : Color(white: between(0.59, 0.96, weight))
        let text = Text(CueKernel.label(key, camelot: camelot)).font(Theme.text(12.5, weight > 0.5 ? .semibold : .regular)).foregroundStyle(ink)
        g.draw(text, at: CGPoint(x: mid.x + cos(angle) * far, y: mid.y + sin(angle) * far))
    }
}

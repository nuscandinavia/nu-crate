import SwiftUI
import StudioKit

struct SettingsPress: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { configuration.label.opacity(configuration.isPressed ? 0.7 : 1) }
}

struct SettingsCard<Drawing: View>: View {
    let name: String
    var note: String?
    var spoken: String?
    let on: Bool
    var ready = true
    var height: CGFloat = 68
    var gap: CGFloat = 7
    let choose: () -> Void
    @ViewBuilder let drawing: Drawing
    @State private var hover = false
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        Button(action: choose) {
            VStack(spacing: gap) {
                drawing.frame(maxWidth: .infinity).frame(height: height).background(Theme.paper).clipShape(shape)
                    .overlay(shape.strokeBorder(on ? Theme.ink : hover && enabled ? Theme.tertiary : Theme.faint, lineWidth: on ? 1.5 : 1))
                VStack(spacing: 2) {
                    Text(name).font(Theme.text(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Theme.ink : ready ? Theme.secondary : Theme.tertiary)
                    if let note { Worded(note).font(Theme.text(12.5)).foregroundStyle(ready ? Theme.tertiary : Theme.secondary) }
                }.lineLimit(1)
            }.contentShape(Rectangle())
        }
        .buttonStyle(SettingsPress()).onHover { hover = $0 }
        .accessibilityLabel(spoken ?? name).accessibilityValue(note ?? "").accessibilityAddTraits(on ? .isSelected : [])
    }
}

struct StemChoice: View {
    var missing: (StemModel) -> String? = { $0.missing }
    var seconds: (StemModel) -> Double? = { _ in nil }
    @AppStorage(StemModel.key) private var chosen = StemModel.usual.rawValue
    @ObservedObject private var fetch = StemFetch.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            cards
            if AnalysisEngine.included { StemOffer().padding(.top, 6) }
        }
    }

    private var cards: some View {
        HStack(spacing: 12) {
            ForEach(StemModel.allCases) { model in
                let missing = missing(model)
                SettingsCard(name: model.name, note: missing == nil ? words(model) : "Not installed", on: chosen == model.rawValue && missing == nil, ready: missing == nil, height: 92) { chosen = model.rawValue } drawing: {
                    StemSketch(clean: model == .demucs).opacity(missing == nil ? 1 : 0.35)
                }.disabled(missing != nil)
            }
        }.accessibilityElement(children: .contain).accessibilityLabel("Audio decomposition")
    }

    private func words(_ model: StemModel) -> String {
        guard let time = seconds(model).map({ Int($0.rounded()) }) else { return model.trade }
        return "\(model.trade) · ~\(time < 60 ? "" : "\(time / 60) min ")\(time % 60) s per track"
    }
}

private struct StemSketch: View {
    let clean: Bool

    private static func level(_ lane: Int, _ beat: Double) -> Double {
        func notes(_ list: [(Double, Double)], _ shape: (Double, Double) -> Double) -> Double {
            list.first { beat >= $0.0 && beat < $0.1 }.map { shape(beat - $0.0, $0.1 - beat) } ?? 0
        }
        switch lane {
        case 0:
            return [(0, 0.85), (1, 1), (2.5, 0.8), (3, 1), (4, 0.85), (5, 1), (5.75, 0.5), (6.5, 0.8), (7, 1)].map { hit, force in
                beat < hit ? 0 : force * exp((hit - beat) * 6)
            }.max() ?? 0
        case 1:
            return notes([(0, 0.9), (1.25, 2.25), (2.5, 3.75), (4, 5.4), (5.75, 7.5)]) { from, left in min(1, from * 14) * min(1, left * 7) * (0.72 + 0.12 * cos(from * 21)) }
        case 2:
            return notes([(0.5, 1.2), (1.35, 2.7), (4.4, 5.1), (5.25, 5.9), (6.05, 7.4)]) { from, left in min(1, from * 5) * min(1, left * 2.4) * (0.7 + 0.3 * abs(sin(from * 5.5 + 0.8))) }
        default:
            return notes([(0, 3.85), (4, 7.9)]) { from, left in min(1, 0.25 + from * 0.28) * min(1, left * 3) * 0.75 }
        }
    }

    var body: some View {
        Canvas { g, size in
            let inset: CGFloat = 13, gap: CGFloat = 3, bar: CGFloat = clean ? 1.5 : 3, pitch: CGFloat = clean ? 2.5 : 5
            let height = (size.height - 2 * inset - 3 * gap) / 4, wide = size.width - 2 * inset
            func draw(_ lane: Int, _ n: Int, _ level: Double, _ shade: Double) {
                let tall = max(1, height * min(1, level)), middle = inset + CGFloat(lane) * (height + gap) + height / 2
                g.fill(Path(roundedRect: CGRect(x: inset + CGFloat(n) * pitch, y: middle - tall / 2, width: bar, height: tall), cornerRadius: min(bar, tall) / 2), with: .color(StemInk.shade(lane == 0, shade)))
            }
            for n in 0..<Int((wide + pitch - bar) / pitch) {
                let beat = Double(n) * Double(pitch / wide) * 8, levels = [2, 3, 1, 0].map { Self.level($0, beat) }
                for lane in 0..<4 {
                    let leak = clean ? 0 : 0.45 * (levels.enumerated().filter { $0.offset != lane }.map(\.element).max() ?? 0)
                    if levels[lane] > max(0.1, leak) { draw(lane, n, levels[lane], 1) } else { draw(lane, n, leak, 0.42) }
                }
            }
        }.accessibilityHidden(true)
    }
}

struct RowChoice: View {
    @AppStorage(RowSize.key) private var chosen = RowSize.initial
    @AppStorage("studio.artFill") private var fill = true

    var body: some View {
        HStack(spacing: 10) {
            ForEach(RowSize.allCases, id: \.self) { size in
                SettingsCard(name: size.name, on: chosen == size.rawValue, height: 60, gap: 5) { chosen = size.rawValue } drawing: {
                    RowSketch(row: CGFloat(size.rawValue) / 2, fill: fill)
                }.frame(width: 148)
            }
        }.accessibilityElement(children: .contain).accessibilityLabel("Rows")
    }
}

private struct RowSketch: View {
    let row: CGFloat
    let fill: Bool

    var body: some View {
        Canvas { g, size in
            for n in 0..<Int((size.height / row).rounded(.up)) {
                let top = CGFloat(n) * row, tone = [0.3, 0.75, 0.5, 0.2][n % 4]
                let art = fill ? CGRect(x: 12, y: top, width: 24, height: row - 1) : CGRect(x: 24 - (row - 5) / 2, y: top + 2, width: row - 5, height: row - 5)
                g.fill(Path(roundedRect: art, cornerRadius: fill ? 0 : 2), with: .color(Color(white: tone)))
                g.fill(Path(roundedRect: CGRect(x: 48, y: top + row / 2 - 4.5, width: [58, 70, 50, 64][n % 4], height: 3), cornerRadius: 1.5), with: .color(Color(white: 0.75)))
                g.fill(Path(roundedRect: CGRect(x: 48, y: top + row / 2 + 1.5, width: [38, 30, 44, 34][n % 4], height: 2), cornerRadius: 1), with: .color(Color(white: 0.4)))
                g.fill(Path(CGRect(x: 0, y: top + row - 1, width: size.width, height: 1)), with: .color(Color(white: 0.2)))
            }
        }.accessibilityHidden(true)
    }
}

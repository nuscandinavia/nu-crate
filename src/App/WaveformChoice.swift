import SwiftUI
import StudioKit

struct WaveformChoice: View {
    @AppStorage(WaveShape.key) private var chosen = WaveShape.standard
    @State private var hover: WaveShape?

    var body: some View {
        HStack(spacing: 10) {
            ForEach(WaveShape.allCases, id: \.self) { tile($0) }
        }
        .accessibilityElement(children: .contain).accessibilityLabel("Waveform shape")
    }

    private func tile(_ value: WaveShape) -> some View {
        let on = chosen == value, outline = RoundedRectangle(cornerRadius: 9, style: .continuous)
        return Button { chosen = value } label: {
            VStack(spacing: 7) {
                WaveformSketch(shape: value)
                    .frame(width: 148, height: 68)
                    .clipShape(outline)
                    .overlay(outline.strokeBorder(on ? Theme.ink : hover == value ? Theme.tertiary : Theme.faint, lineWidth: on ? 1.5 : 1))
                Text(value.name).font(Theme.text(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Theme.ink : Theme.secondary)
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 ? value : hover == value ? nil : hover }
        .help(value == .full ? "Mirrored · overview and track list" : "Half · lows at the bottom · more room for the track list")
        .accessibilityLabel(value.name).accessibilityAddTraits(on ? .isSelected : [])
    }
}

struct WaveMark: Shape {
    let half: Bool
    private static let bars: [CGFloat] = [0.34, 0.72, 1, 0.52, 0.84, 0.4]

    func path(in area: CGRect) -> Path {
        Path { p in
            let step = area.width / CGFloat(Self.bars.count), wide = step * 0.5, line: CGFloat = 1.5
            for (n, bar) in Self.bars.enumerated() {
                let x = area.minX + (CGFloat(n) + 0.5) * step - wide / 2
                let tall = half ? bar * (area.height * 0.62) : bar * area.height
                let y = half ? area.midY + area.height * 0.36 - tall : area.midY - tall / 2
                p.addRoundedRect(in: CGRect(x: x, y: y, width: wide, height: tall), cornerSize: CGSize(width: wide / 2, height: wide / 2))
            }
            if half { p.addRect(CGRect(x: area.minX, y: area.midY + area.height * 0.36 + 1.5, width: area.width, height: line)) }
        }
    }
}

struct WaveformSegments: View {
    @AppStorage(WaveShape.key) private var chosen = WaveShape.standard
    @State private var hover: WaveShape?
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        HStack(spacing: 0) {
            ForEach(WaveShape.allCases, id: \.self) { item in
                let on = item == chosen && enabled
                Button { chosen = item } label: {
                    WaveMark(half: item == .half).frame(width: 19, height: 15).padding(.horizontal, 12).frame(height: 34)
                        .foregroundStyle(on ? Color.black : !enabled ? Theme.tertiary : hover == item ? Theme.ink : Theme.secondary)
                        .background(Capsule(style: .circular).fill(on ? Theme.ink : .clear))
                        .contentShape([.interaction, .focusEffect], Capsule(style: .circular))
                }
                .onHover { hover = $0 ? item : hover == item ? nil : hover }
                .help(item.name + " waveforms").accessibilityLabel(item.name + " waveforms").accessibilityAddTraits(item == chosen ? .isSelected : [])
            }
        }
        .overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge).allowsHitTesting(false))
        .accessibilityElement(children: .contain).accessibilityLabel("Waveform shape")
    }
}

struct WaveformSketch: View {
    let shape: WaveShape
    @AppStorage(WaveTone.key) private var colored = false
    @Environment(\.displayScale) private var scale
    private static let song = ProfileTrack.example
    private static let bands = ProfileWave.bands(song)
    private static let grid = StudioGrid(bpm: song.bpm, origin: 0, cues: [
        .init(slot: "A", at: 16 * song.bar, pink: false), .init(slot: "C", at: 48 * song.bar, pink: false), .init(slot: "E", at: 116 * song.bar, pink: true),
        .init(slot: "M", at: 48 * song.bar, pink: false), .init(slot: "M", at: 80 * song.bar, pink: true)])

    var body: some View {
        GeometryReader { area in
            let axis = WaveAxis(start: 0, span: Double(Self.song.bars) * Self.song.bar, width: area.size.width)
            if let wave = DeckPaint.image(bands: Self.bands, axis: axis, height: area.size.height, pixels: scale, version: Self.grid, overview: true, shape: shape, tones: colored ? Self.grid.tones : []) {
                Image(decorative: wave, scale: scale)
            }
        }.padding(.vertical, 8).background(Theme.paper).accessibilityHidden(true)
    }
}

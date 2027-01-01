import SwiftUI
import StudioKit

struct BrowserArtChoice: View {
    @AppStorage("studio.artFill") private var fill = true
    @State private var hover: Bool?

    var body: some View {
        HStack(spacing: 10) {
            tile(false, "Whole cover")
            tile(true, "Fills the row")
        }
        .accessibilityElement(children: .contain).accessibilityLabel("Cover in the list")
    }

    private func tile(_ value: Bool, _ name: String) -> some View {
        let on = fill == value, shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        return Button { fill = value } label: {
            VStack(spacing: 5) {
                BrowserArtSketch(fill: value)
                    .frame(width: 148, height: 60)
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(on ? Theme.ink : hover == value ? Theme.tertiary : Theme.faint, lineWidth: on ? 1.5 : 1))
                Text(name).font(Theme.text(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Theme.ink : Theme.secondary)
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 ? value : hover == value ? nil : hover }
        .help(value ? "Full row height · cropped" : "Uncropped · with margin")
        .accessibilityLabel(name).accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct BrowserArtSketch: View {
    let fill: Bool

    var body: some View {
        Canvas { g, size in
            let row = size.height / 2
            for n in 0..<2 {
                let top = CGFloat(n) * row, side = row - 10
                let art = fill ? CGRect(x: 12, y: top, width: 46, height: row - 1) : CGRect(x: 23, y: top + 4.5, width: side, height: side)
                let clip = Path(roundedRect: art, cornerRadius: fill ? 0 : 3)
                let across = art.width * 0.72, x = art.midX, y = art.midY
                var cover = g
                cover.clip(to: clip)
                cover.fill(clip, with: .color(Color(white: n == 0 ? 0.3 : 0.75)))
                let ink = Color(white: n == 0 ? 0.96 : 0.13)
                cover.fill(Path(ellipseIn: CGRect(x: x - across / 2, y: y - across / 2, width: across, height: across)), with: .color(ink))
                cover.fill(Path(ellipseIn: CGRect(x: x - across / 7, y: y - across / 7, width: across / 3.5, height: across / 3.5)),
                           with: .color(Color(white: n == 0 ? 0.3 : 0.75)))
                g.fill(Path(roundedRect: CGRect(x: 68, y: top + row / 2 - 6.5, width: n == 0 ? 50 : 62, height: 4), cornerRadius: 2), with: .color(Color(white: 0.75)))
                g.fill(Path(roundedRect: CGRect(x: 68, y: top + row / 2 + 2, width: n == 0 ? 34 : 26, height: 3), cornerRadius: 1.5), with: .color(Color(white: 0.4)))
                if n == 0 { g.fill(Path(CGRect(x: 0, y: row - 1, width: size.width, height: 1)), with: .color(Color(white: 0.2))) }
            }
        }.background(Theme.paper).accessibilityHidden(true)
    }
}

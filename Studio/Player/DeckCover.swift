import SwiftUI
#if canImport(StudioKit)
import StudioKit
#endif

struct DeckCover: View {
    let number: Int
    let selected: Bool
    let side: CGFloat
    let path: String
    let artwork: String?
    let override: String?
    var ejects = false
    @State private var hover = false
    @State private var loaded: (key: [String], image: CGImage?)?
    @State private var turn = 0
    private var key: [String] { [path, artwork ?? "", override ?? ""] }
    private var image: CGImage? {
        if let loaded, loaded.key == key { return loaded.image }
        return ready
    }
    private var ready: CGImage? {
        #if canImport(StudioKit)
        return path.isEmpty ? nil : [160, 72].lazy.compactMap { TrackArt.cached(path, artwork, width: $0, override: override) }.first
        #else
        return nil
        #endif
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
        ZStack(alignment: .topLeading) {
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).scaledToFill()
                    .frame(width: side, height: side).clipShape(shape)
                    .overlay { if ejects && hover { shape.fill(.black.opacity(0.66)) } }
                    .overlay(shape.strokeBorder(selected ? StudioInk.ink : .white.opacity(0.13),lineWidth: selected ? 1.5 : 1))
                badge
                if ejects && hover { symbol(StudioInk.ink) }
            } else {
                Text("\(number)").font(.system(size: side * 0.36, weight: .semibold).monospacedDigit())
                    .opacity(ejects && hover ? 0 : 1)
                    .overlay { if ejects && hover { symbol(selected ? .black : StudioInk.ink) } }
                    .frame(width: side, height: side)
                    .foregroundStyle(selected ? Color.black : StudioInk.ink)
                    .background(shape.fill(selected ? StudioInk.ink : .black))
                    .overlay(shape.strokeBorder(selected ? .clear : StudioInk.edge))
            }
        }
        .frame(width: side, height: side)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        #if canImport(StudioKit)
        .onReceive(StudioCovers.changed) { if $0.contains(path) { turn += 1 } }
        #endif
        .task(id: key + ["\(turn)"]) {
            #if canImport(StudioKit)
            let wanted = key
            let result = path.isEmpty ? nil : await TrackArt.load(path, artwork, override: override)
            if !Task.isCancelled { loaded = (wanted, result ?? ready) }
            #endif
        }
    }

    private func symbol(_ ink: Color) -> some View {
        Image(systemName: "eject.fill").font(.system(size: side * 0.36, weight: .semibold))
            .frame(width: side, height: side).foregroundStyle(ink)
    }
    private var badge: some View {
        Text("\(number)").font(.system(size: 11, weight: .bold).monospacedDigit())
            .frame(width: 16, height: 16)
            .foregroundStyle(selected ? Color.black : StudioInk.ink)
            .background(corner(4).fill(selected ? StudioInk.ink : Color(white: 0.26)))
            .padding([.trailing, .bottom], 1.5)
            .background(corner(5).fill(.black))
    }
    private func corner(_ radius: CGFloat) -> UnevenRoundedRectangle {
        UnevenRoundedRectangle(topLeadingRadius: 4, bottomTrailingRadius: radius, style: .continuous)
    }
}

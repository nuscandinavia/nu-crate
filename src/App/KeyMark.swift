import SwiftUI
import StudioKit

struct KeyMark: View {
    let act: String
    var badge: String?
    var ink = Theme.secondary

    static func size(_ act: String) -> CGFloat { act.hasPrefix("memory.") || act == "grid.set" ? 10 : 11 }

    var body: some View {
        if let badge { KeyBadge(letter: badge, solid: KeyIcon.letter(act) != nil, fill: ink) }
        else if let icon = KeyIcon.image(act, Self.size(act)) { Image(nsImage: icon).renderingMode(.template).foregroundStyle(ink).accessibilityHidden(true) }
    }
}

struct KeyBadge: View {
    let letter: String, solid: Bool, fill: Color
    var body: some View {
        Text(letter).font(.system(size: 10.5, weight: .bold)).foregroundStyle(solid ? Color.black : fill).frame(width: 15, height: 15)
            .background(solid ? fill : .clear)
            .overlay { if !solid { Rectangle().strokeBorder(fill.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [2, 2])) } }
            .accessibilityHidden(true)
    }
}

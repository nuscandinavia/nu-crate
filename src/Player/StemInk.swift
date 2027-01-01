import SwiftUI

enum StemInk {
    static let side: CGFloat = 78

    static func rgb(_ vocals: Bool) -> UInt32 { CueSwatch.rgb(false, vocals ? 45 : 1) }
    static func tones(_ vocals: Bool) -> [WaveTone] { [WaveTone(at: 0, rgb: rgb(vocals))] }
    static func shades(_ vocals: Bool) -> [Color] { [0.5, 1, 1.78].map { shade(vocals, $0) } }
    static func shade(_ vocals: Bool, _ level: Double) -> Color {
        let word = rgb(vocals), part = { (shift: UInt32) in
            let value = Double(word >> shift & 255) / 255
            return level <= 1 ? value * level : value + (1 - value) * (level - 1)
        }
        return Color(.sRGB, red: part(16), green: part(8), blue: part(0))
    }
}

struct StemName: View {
    let name: String, vocals: Bool

    var body: some View {
        HStack(spacing: 7) {
            RoundedRectangle(cornerRadius: 1.5, style: .continuous).fill(StemInk.shade(vocals, 1)).frame(width: 9, height: 9)
            Text(name).fixedSize()
        }.frame(width: StemInk.side, alignment: .leading)
    }
}

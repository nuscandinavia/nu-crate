import SwiftUI
import StudioKit

@_silgen_name("nu_studio_passage")
private func fillPassage(_ out: UnsafeMutablePointer<Float>, _ count: Int, _ rate: Double, _ beat: Double, _ drop: Double)

struct PlayerWave: Sendable {
    typealias Bands = SIMD3<Double>
    static let example = PlayerWave()
    private static let inks = [DeckPaint.color(0x146bf5), DeckPaint.color(0xff8a21), DeckPaint.color(0xd9e1ec)].map { Color(cgColor: $0) }
    private static let plain = Color(white: 0.3)
    private let near, whole: [Bands]
    private let beat: Double, drop = 4.0, now = 8.0

    private init() {
        let rate = 22_050.0, length = 60 / 174.0
        var sound = [Float](repeating: 0, count: Int(rate * length * 16))
        fillPassage(&sound, sound.count, rate, length, length * drop)
        near = Self.read(WaveBands.build(sound, rate), 1)
        whole = Self.read(ProfileWave.bands(.example), 0)
        beat = length * rate / 80
    }
    private static func read(_ wave: WaveBands?, _ level: Int) -> [Bands] {
        guard let wave, wave.levels.indices.contains(level) else { return [] }
        let part = wave.levels[level], bytes = [UInt8](wave.data[part.start..<part.start + part.count * 3])
        let all = stride(from: 0, to: bytes.count, by: 3).map { Bands(Double(bytes[$0]), Double(bytes[$0 + 1]), Double(bytes[$0 + 2])) }
        let top = max(1, all.lazy.map { $0.sum() }.max() ?? 1)
        return all.map { $0 / top }
    }

    func close(_ g: inout GraphicsContext, _ size: CGSize, _ kind: String?) {
        let first = Int(now * beat - size.width / 2), columns = (0..<Int(size.width)).map { near.indices.contains(first + $0) ? near[first + $0] : .zero }
        paint(&g, size, columns, kind, half: false, room: size.height / 2 - min(9, size.height * 0.1))
        for k in Int(-drop)..<Int(16 - drop) {
            let x = (drop + Double(k)) * beat - Double(first)
            let tall = k % 4 == 0 ? min(7, size.height * 0.09) : min(4, size.height * 0.06)
            for y in [0, size.height - tall] { g.fill(Path(CGRect(x: x.rounded(), y: y, width: 1, height: tall)), with: .color(Color(white: k % 4 == 0 ? 0.9 : 0.5))) }
        }
    }
    func overview(_ g: inout GraphicsContext, _ size: CGSize, _ kind: String?, half: Bool) {
        let count = max(1, Int(size.width))
        let columns = (0..<count).map { n -> Bands in
            whole[n * whole.count / count..<max(n * whole.count / count + 1, (n + 1) * whole.count / count)].max { $0.sum() < $1.sum() } ?? .zero
        }
        paint(&g, size, columns, kind, half: half, room: half ? size.height - 8 : size.height / 2 - 4)
    }
    private func paint(_ g: inout GraphicsContext, _ size: CGSize, _ columns: [Bands], _ kind: String?, half: Bool, room: Double) {
        let base = half ? size.height - 3 : size.height / 2
        func bar(_ x: Int, _ from: Double, _ to: Double) -> CGRect {
            half ? CGRect(x: Double(x), y: base - to * room, width: 1, height: (to - from) * room) : CGRect(x: Double(x), y: base - to * room, width: 1, height: max(0.5, 2 * to * room))
        }
        guard kind == "threeBand" else {
            for (x, band) in columns.enumerated() { g.fill(Path(bar(x, 0, band.sum())), with: .color(Self.ink(band, kind))) }
            return
        }
        var parts = [Path(), Path(), Path()]
        for (x, band) in columns.enumerated() {
            if half {
                var foot = 0.0
                for n in 0..<3 { parts[n].addRect(bar(x, foot, foot + band[n])); foot += band[n] }
            } else {
                parts[0].addRect(bar(x, 0, band.sum()))
                parts[1].addRect(bar(x, 0, band.y + band.z))
                parts[2].addRect(bar(x, 0, band.z))
            }
        }
        for (path, ink) in zip(parts, Self.inks) { g.fill(path, with: .color(ink)) }
    }
    private static func ink(_ band: Bands, _ kind: String?) -> Color {
        let total = max(band.sum(), 0.001)
        switch kind {
        case "blue":
            let light = min(1, (0.35 * band.y + 1.3 * band.z) / total)
            return Color(red: 0.05 + 0.75 * light, green: 0.36 + 0.55 * light, blue: 0.95 + 0.05 * light)
        case "rgb":
            let shares = Bands(band.x, 0.85 * band.y, 1.25 * band.z), top = max(shares.max(), 0.001)
            let mix = shares / top * 0.88 + 0.12
            return Color(red: mix.x, green: mix.y * 0.85, blue: mix.z)
        default: return plain
        }
    }
}

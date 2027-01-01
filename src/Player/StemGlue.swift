import SwiftUI

struct StemGlue: Equatable {
    static let title = "Intelligent sidechain"
    static let key = "studio.stemGlue", depthKey = "studio.stemGlueDepth"
    static let standard = false
    static let usual = 6.0, range = 2.0...12.0

    let on: Bool
    let depth: Double

    static func bounded(_ depth: Double) -> Double {
        depth.isFinite ? min(range.upperBound, max(range.lowerBound, (depth * 2).rounded() / 2)) : usual
    }
    static func part(_ depth: Double) -> Double { (bounded(depth) - range.lowerBound) / (range.upperBound - range.lowerBound) }
    static func depth(_ part: Double) -> Double { bounded(range.lowerBound + part * (range.upperBound - range.lowerBound)) }
    static func name(_ depth: Double) -> String { bounded(depth).formatted(.number.precision(.fractionLength(0...1)).locale(Locale(identifier:"en_US"))) + " dB" }
    static var saved: StemGlue {
        let defaults = UserDefaults.standard
        return StemGlue(on:defaults.object(forKey:key) as? Bool ?? standard, depth:bounded(defaults.object(forKey:depthKey) as? Double ?? usual))
    }
}

struct GlueScene: View, Animatable {
    static let lane: CGFloat = 34, gap: CGFloat = 7
    static let height = 2 * lane + gap
    private static let beats = 8, beat = 60 / 128.0
    var amount: Double
    var animatableData: Double {
        get { amount }
        set { amount = newValue }
    }

    static func dip(_ time: Double) -> Double {
        let since = time.truncatingRemainder(dividingBy:beat), rest = (beat * 0.5 - 0.035) / 2.3
        let left = time < beat ? 0 : exp(-(beat - 0.039) / rest)
        if since > beat - 0.004 { return 1 - exp(-(since - beat + 0.004) / 0.003) * (1 - left) }
        return since < 0.035 ? 1 - exp(-(since + 0.004) / 0.003) * (1 - left) : exp(-(since - 0.035) / rest)
    }
    private static func kick(_ time: Double) -> Double {
        let since = time.truncatingRemainder(dividingBy:beat)
        return min(1, since / 0.003) * exp(-since / 0.075)
    }
    private static func voice(_ time: Double) -> Double {
        let phrase = time / beat, word = phrase.truncatingRemainder(dividingBy:2.6)
        let swell = min(1, word / 0.18) * min(1, max(0, 2.6 - word) / 0.5)
        return swell * (0.62 + 0.14 * sin(phrase * 5.1) + 0.10 * sin(phrase * 11.7 + 1) + 0.09 * sin(phrase * 37 + 2) + 0.05 * sin(phrase * 91))
    }

    var body: some View {
        HStack(spacing:0) {
            VStack(alignment:.leading, spacing:Self.gap) {
                StemName(name:"Kick", vocals:false).frame(height:Self.lane)
                StemName(name:"Vocals", vocals:true).frame(height:Self.lane)
            }
            .font(SceneInk.label).foregroundStyle(StudioInk.ink)
            Canvas { ink, size in
                let whole = Double(Self.beats) * Self.beat, columns = Int(size.width * 2)
                func shape(_ top: CGFloat, _ least: Double, _ level: (Double) -> Double) -> Path {
                    var path = Path()
                    let middle = top + Self.lane / 2
                    let points = (0...columns).map { n in
                        (x:Double(n) / 2, y:max(least, level(whole * Double(n) / Double(columns))) * Self.lane / 2)
                    }
                    path.move(to:CGPoint(x:0, y:middle))
                    points.forEach { path.addLine(to:CGPoint(x:$0.x, y:middle - $0.y)) }
                    points.reversed().forEach { path.addLine(to:CGPoint(x:$0.x, y:middle + $0.y)) }
                    path.closeSubpath()
                    return path
                }
                let second = Self.lane + Self.gap
                ink.fill(shape(second, 0.02, Self.voice), with:.color(StemInk.shade(true, 0.3)))
                for (part, sizes) in [(false, [1, 0.62, 0.3]), (true, [1, 0.72, 0.26])] {
                    for (size, shade) in zip(sizes, StemInk.shades(part)) {
                        ink.fill(shape(part ? second : 0, size == 1 ? 0.02 : 0) { size * (part ? Self.voice($0) * pow(10, -amount * Self.dip($0) / 20) : Self.kick($0)) }, with:.color(shade))
                    }
                }
            }
        }
        .frame(height:Self.height)
    }
}

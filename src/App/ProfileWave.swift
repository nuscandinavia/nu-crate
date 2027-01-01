import AppKit

enum ProfileWave {
    static func image(_ track: ProfileTrack, _ size: CGSize, _ scale: CGFloat) -> CGImage? {
        DeckPaint.image(bands: bands(track), axis: WaveAxis(start: 0, span: Double(track.bars) * track.bar, width: size.width), height: size.height,
                        pixels: scale, version: StudioGrid(bpm: track.bpm, origin: 0, cues: []), overview: true)
    }

    private struct Part {
        let from, to: Int
        let low, mid, high: (Double, Double)
        var drums = false
    }

    private static func parts(_ track: ProfileTrack) -> [Part] {
        let first = track.anchors["drop1"] ?? 48, second = track.anchors["drop2"] ?? 116, outro = track.anchors["outro"] ?? 148
        let rest = second - 36
        return [
            Part(from: 0, to: first - 32, low: (0.03, 0.12), mid: (0.20, 0.34), high: (0.10, 0.22)),
            Part(from: first - 32, to: first - 16, low: (0.48, 0.54), mid: (0.34, 0.40), high: (0.24, 0.32), drums: true),
            Part(from: first - 16, to: first - 1, low: (0.26, 0.04), mid: (0.30, 0.58), high: (0.16, 0.42)),
            Part(from: first - 1, to: first, low: (0, 0), mid: (0.14, 0.03), high: (0.07, 0.01)),
            Part(from: first, to: rest, low: (0.72, 0.72), mid: (0.56, 0.58), high: (0.42, 0.46), drums: true),
            Part(from: rest, to: rest + 16, low: (0.10, 0.03), mid: (0.40, 0.30), high: (0.22, 0.14)),
            Part(from: rest + 16, to: second - 4, low: (0.18, 0.04), mid: (0.26, 0.60), high: (0.14, 0.44)),
            Part(from: second - 4, to: second, low: (0, 0), mid: (0.26, 0.05), high: (0.16, 0.02)),
            Part(from: second, to: outro, low: (0.74, 0.74), mid: (0.58, 0.60), high: (0.46, 0.48), drums: true),
            Part(from: outro, to: track.bars, low: (0.56, 0.34), mid: (0.34, 0.12), high: (0.26, 0.08), drums: true)
        ]
    }

    static func bands(_ track: ProfileTrack) -> WaveBands {
        let steps = 16
        let kick = [1, 0.7, 0.3, 0.45, 0.1, 0.35, 0.3, 0.5, 0.3, 0.45, 1, 0.7, 0.1, 0.35, 0.3, 0.5]
        let snare = [0.45, 0.5, 0.6, 0.5, 1.25, 0.9, 0.5, 0.65, 0.5, 0.65, 0.45, 0.5, 1.25, 0.9, 0.55, 0.7]
        var bytes = Data(capacity: track.bars * steps * 3), seed = UInt32(174)
        func noise(_ floor: Double) -> Double {
            seed = seed &* 1_664_525 &+ 1_013_904_223
            return floor + (1 - floor) * Double(seed >> 16) / 65_535
        }
        for part in parts(track) {
            let count = (part.to - part.from) * steps
            var bar = 1.0
            for n in 0..<count {
                let along = Double(n) / Double(count), beat = n % steps, turn = n % (steps * 8) >= steps * 8 - 8
                func level(_ range: (Double, Double)) -> Double { range.0 + (range.1 - range.0) * along }
                if beat == 0 { bar = noise(part.drums ? 0.88 : 0.7) }
                let swell = part.drums ? 1 : 0.82 + 0.18 * sin(Double(n) / 21)
                let low = level(part.low) * (part.drums ? kick[beat] * (turn ? 0.25 : 1) : 1) * noise(0.6)
                let mid = level(part.mid) * bar * swell * (part.drums ? snare[beat] * noise(0.55) : beat % 4 == 0 ? noise(0.85) : noise(0.35))
                let high = level(part.high) * bar * (part.drums ? snare[beat] * noise(0.5) : beat % 4 == 0 ? noise(0.8) : noise(0.3))
                let fit = 254 / max(1, low + mid + high)
                bytes.append(contentsOf: [low, mid, high].map { UInt8($0 * fit) })
            }
        }
        return WaveBands(data: bytes, levels: [WaveBands.Level(start: 0, count: track.bars * steps, rate: Double(steps) / track.bar)])
    }
}

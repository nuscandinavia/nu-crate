import AppKit
import CoreText
import os

@_silgen_name("nu_studio_preview")
private func drawPreview(_ analysis: UnsafePointer<CChar>, _ duration: Double,
                         _ times: UnsafePointer<Double>, _ colors: UnsafePointer<UInt8>, _ count: Int,
                         _ pixels: UnsafeMutablePointer<UInt32>, _ width: Int,
                         _ centers: UnsafeMutablePointer<Int16>, _ loops: UnsafePointer<StripLoop>, _ looped: Int, _ colored: Bool) -> Int32

private struct StripLoop {
    let at, end: Double, rgb, active: UInt32
}

// A repeated playlist entry shares its strip. Only changes to the timeline,
// analysis identity, cue colors or display width invalidate a finished image.
struct StripRequest: Hashable {
    let path, stamp: String
    let duration: Double
    let width: Int
    let hot: [String: Double]
    let memory: [Double]
    let pinkHot: [String]
    let pinkMemory: [Double]
    let manualColors: [String: Bool]?
    let cueColors: CueColors?
    let cueLoops: CueLoops?
    let colored: Bool

    init(_ song: Song, width: CGFloat) {
        path = song.anlz
        stamp = song.stamp
        duration = song.duration
        self.width = Int((width * 2).rounded())
        hot = song.hot
        memory = song.memory
        pinkHot = song.pinkHot
        pinkMemory = song.pinkMemory
        manualColors = song.manualColors
        cueColors = song.cueColors
        cueLoops = song.cueLoops
        colored = UserDefaults.standard.bool(forKey: WaveTone.key)
    }
}

// One producer for the visible rows. No timers, player dependency or disk cache.
private actor PreviewImages {
    static let shared = PreviewImages()
    private static let slots = ["A","B","C","D","E","F","G","H"]
    private let font: CTFont
    private let letters: [CGGlyph]
    private let offsets: [CGPoint]
    private let space = CGColorSpace(name: CGColorSpace.sRGB)!

    init() {
        let face = NSFont.systemFont(ofSize: 17, weight: .heavy) as CTFont
        let characters = Array("ABCDEFGH".utf16)
        var glyphs = [CGGlyph](repeating: 0, count: 8)
        var bounds = [CGRect](repeating: .zero, count: 8)
        CTFontGetGlyphsForCharacters(face, characters, &glyphs, 8)
        CTFontGetBoundingRectsForGlyphs(face, .horizontal, glyphs, &bounds, 8)
        font = face
        letters = glyphs
        offsets = bounds.map { CGPoint(x: -$0.midX, y: 54 - $0.midY) }
    }

    func image(_ key: StripRequest, raw: [RawPoint]?) -> CGImage? {
        guard !Task.isCancelled else { return nil }
        if let cached = BrowserStrips.cached(key) { return cached }
        let w = key.width
        guard (192...1024).contains(w),
              let g = CGContext(data: nil, width: w, height: 64, bitsPerComponent: 8, bytesPerRow: w * 4,
                                space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let pixels = g.data?.bindMemory(to: UInt32.self, capacity: w * 64) else { return nil }

        let times = Self.slots.map { key.hot[$0] ?? -1 } + key.memory
        var colors = Self.slots.map { UInt8(key.pinkHot.contains($0) ? 45 : 1) }
        colors += key.memory.map { key.pinkMemory.contains($0) ? 1 : 7 }
        // On original cues, recover legacy palette entries hidden by the
        // editor's two-state representation. Explicit edits take precedence.
        for point in raw ?? [] {
            let time = Double(point.time_ms) / 1000
            if point.kind == 0 {
                if let i = key.memory.firstIndex(of: time), (colors[8+i] == 1) == (point.color_id == 1) {
                    colors[8+i] = UInt8(clamping: point.color_id)
                }
            } else if (1...9).contains(point.kind), point.kind != 4 {
                let i = point.kind - (point.kind > 4 ? 2 : 1)
                if times[i] == time, (colors[i] == 45) == (point.color_code == 45),
                   key.manualColors?[Self.slots[i]] == nil {
                    colors[i] = UInt8(clamping: point.color_code)
                }
            }
        }
        if let chosen = key.cueColors {
            for (i, slot) in Self.slots.enumerated() { chosen.hot[slot].map { colors[i] = UInt8(clamping: $0) } }
            for (i, at) in key.memory.enumerated() { chosen.memory(at).map { colors[8+i] = UInt8(clamping: $0) } }
        }
        let kept = key.cueLoops ?? CueLoops.raw(raw, hot: key.hot, memory: key.memory)
        let cues = kept.isEmpty ? [] : zip(times, colors).enumerated().map { i, cue in
            StudioGrid.Cue(slot: i < 8 ? Self.slots[i] : "M", at: cue.0, pink: false, rgb: CueSwatch.rgb(i > 7, Int(cue.1)))
        }
        let loops = kept.spans(cues.filter { $0.at >= 0 }).map {
            StripLoop(at: $0.mark.at, end: $0.mark.end, rgb: $0.cue?.shade ?? 0xf5f5f5, active: $0.active ? 1 : 0)
        }
        var centers = [Int16](repeating: -1, count: 8)
        let status = key.path.withCString {
            drawPreview($0, key.duration, times, colors, times.count, pixels, w, &centers, loops, loops.count, key.colored)
        }
        guard status > 0, !Task.isCancelled else { return nil }

        // Native glyphs over Rust's RGBA raster. A single CGImage also keeps
        // scrolling from reshaping labels or rebuilding a view per marker.
        if !key.hot.isEmpty {
            var positions = offsets
            for i in centers.indices { positions[i].x += centers[i] < 0 ? -20 : CGFloat(centers[i]) }
            g.setFillColor(gray: 0, alpha: 1)
            CTFontDrawGlyphs(font, letters, positions, 8, g)
        }
        guard let result = g.makeImage() else { return nil }
        BrowserStrips.keep(result, key)
        return result
    }
}

enum BrowserStrips {
    private struct Ring {
        var images = [StripRequest: CGImage]()
        var order = [StripRequest]()
        var oldest = 0
    }
    private static let limit = 64
    private static let ring = OSAllocatedUnfairLock(uncheckedState: Ring())

    static func cached(_ key: StripRequest) -> CGImage? { ring.withLockUnchecked { $0.images[key] } }

    static func keep(_ image: CGImage, _ key: StripRequest) {
        ring.withLockUnchecked { state in
            if state.images.updateValue(image, forKey: key) != nil { return }
            if state.order.count < limit { state.order.append(key); return }
            state.images[state.order[state.oldest]] = nil
            state.order[state.oldest] = key
            state.oldest = (state.oldest + 1) % limit
        }
    }

    static func load(_ key: StripRequest, raw: [RawPoint]?) async -> CGImage? { await PreviewImages.shared.image(key, raw: raw) }
}

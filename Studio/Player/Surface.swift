// Same raster, sample spacing and layer motion as NU CRATE Compare. Native sample rates throughout.
import SwiftUI
import Combine
import CoreText
import AVFoundation
import Accelerate

@_silgen_name("nu_deck_bands")
private func computeDeckBands(_ input: UnsafePointer<Float>, _ frames: Int, _ sampleRate: Double,
                              _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int
@_silgen_name("nu_bands_step") private func bandStep(_ frames: Int) -> Int
@_silgen_name("nu_bands_size") private func bandSize(_ frames: Int) -> Int
@_silgen_name("nu_bands_open") private func bandsOpen(_ frames: Int, _ rate: Double) -> OpaquePointer?
@_silgen_name("nu_bands_feed")
private func bandsFeed(_ fed: OpaquePointer, _ left: UnsafePointer<Float>, _ right: UnsafePointer<Float>, _ count: Int) -> Bool
@_silgen_name("nu_bands_done")
private func bandsDone(_ fed: OpaquePointer, _ out: UnsafeMutablePointer<UInt8>?, _ capacity: Int, _ loud: UnsafeMutablePointer<Float>?) -> Int
@_silgen_name("nu_pcm_open")
private func pcmOpen(_ path: UnsafePointer<UInt8>?, _ length: Int, _ frames: UnsafeMutablePointer<Int>,
                     _ rate: UnsafeMutablePointer<Double>) -> OpaquePointer?
@_silgen_name("nu_pcm_close") private func pcmClose(_ sound: OpaquePointer)
@_silgen_name("nu_pcm_bands")
private func pcmBands(_ sound: OpaquePointer, _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ loud: UnsafeMutablePointer<Float>) -> Int
@_silgen_name("nu_pcm_sides")
private func pcmSides(_ sound: OpaquePointer, _ from: Int, _ count: Int, _ left: UnsafeMutablePointer<Float>,
                      _ right: UnsafeMutablePointer<Float>) -> Bool

final class PlainSound {
    private let core: OpaquePointer
    let frames: Int, rate: Double

    init?(_ file: AVAudioFile) {
        var path = file.url.path, frames = 0, rate = 0.0
        guard let core = path.withUTF8({ pcmOpen($0.baseAddress, $0.count, &frames, &rate) }) else { return nil }
        (self.core, self.frames, self.rate) = (core, frames, rate)
        guard Int64(frames) == file.length, rate == file.processingFormat.sampleRate else { return nil }
    }
    deinit { pcmClose(core) }

    func bands() -> WaveBands? {
        var loud = Float(0)
        guard var value = WaveBands.make(frames, rate, { pcmBands(core, $0, $1, &loud) }) else { return nil }
        value.loud = max(0.001, Double(loud))
        return value
    }
    func loudness() -> Loudness.Meter? {
        let meter = Loudness.Meter(rate), size = 32_768
        var left = [Float](repeating: 0, count: size), right = left
        for from in stride(from: 0, to: frames, by: size) {
            let count = min(size, frames - from)
            guard pcmSides(core, from, count, &left, &right) else { return nil }
            meter.feed(left, right, count)
        }
        return meter
    }
}

struct WaveRaster {
    let stride, width, rows, foot: Int
    let unit, base, step, rate: Double
    let mirrored: Bool
}
@_silgen_name("nu_studio_wave")
private func paintWave(_ pixels: UnsafeMutablePointer<UInt32>, _ raster: UnsafePointer<WaveRaster>, _ bins: UnsafePointer<UInt8>,
                       _ count: Int) -> Bool
@_silgen_name("nu_studio_overall")
private func readOverall(_ path: UnsafePointer<CChar>?, _ duration: Double, _ bins: UnsafePointer<UInt8>?, _ count: Int,
                         _ out: UnsafeMutablePointer<UInt8>) -> Double

private struct ToneSpan { let from, rgb: UInt32 }
@_silgen_name("nu_studio_tones")
private func paintTones(_ pixels: UnsafeMutablePointer<UInt32>, _ stride: Int, _ width: Int, _ rows: Int, _ tones: UnsafePointer<ToneSpan>,
                        _ count: Int) -> Bool

struct WaveTone: Equatable {
    static let key = "studio.sectionColors"
    let at: Double, rgb: UInt32
}

enum WaveShape: String, CaseIterable {
    case full, half
    static let key = "studio.waveShape", standard = WaveShape.half
    var name: String { self == .full ? "Full" : "Half" }
}

struct StudioGrid {
    struct Cue: Equatable {
        let slot: String
        let at: Double
        let pink: Bool
        var rgb: UInt32? = nil
        var shade: UInt32 { rgb ?? (slot == "M" ? CueSwatch.rgb(true, pink ? 1 : 7) : CueSwatch.rgb(false, pink ? 45 : 1)) }
        var ink: CGColor {
            rgb.map(DeckPaint.color) ?? (pink ? DeckPaint.pink : slot == "M" ? DeckPaint.memoryBlue : DeckPaint.blue)
        }
    }
    let bpm, origin: Double
    let cues: [Cue]
    var loops: [LoopSpan] = []
    var tempo: TempoMap?
    var missingMap = false
    var tones: [WaveTone] {
        let bare = CueSwatch.rgb(true,0), blue = CueSwatch.rgb(true,7)
        let marks = cues.filter { $0.slot != "M" || $0.shade != bare }.sorted { ($0.at, $0.slot == "M" ? 1 : 0) < ($1.at, $1.slot == "M" ? 1 : 0) }
        return marks.reduce(into: []) { list, cue in
            if let last = list.last, cue.at - last.at < 0.002 { return }
            list.append(WaveTone(at: cue.at, rgb: cue.slot == "M" && cue.shade == blue ? CueSwatch.rgb(false,1) : cue.shade))
        }
    }
    var memory: [Cue] { cues.filter { $0.slot == "M" } }
    var bar: Double { 240 / bpm }
    func numbers(axis: WaveAxis, end: Double) -> [(x: Double, text: String, wide: Double)] {
        guard !missingMap else { return [] }
        let beat = bar / 4, gap = beat * axis.scale
        let count = ([1, 4, 8, 16, 32, 64].first { Double($0) * 4 * gap >= 48 } ?? 128) * 4
        if let tempo {
            return tempo.lines(from: axis.start, to: min(axis.start + axis.span, end), step: count).filter { $0.number >= 0 }.map {
                let text = String($0.number / 4 + 1)
                return (axis.x($0.at), text, Double(text.count) * 7)
            }
        }
        let lo = max(0, Int(floor((axis.start - origin) / beat))), hi = Int(floor((min(axis.start + axis.span, end) - origin) / beat))
        return stride(from: (lo + count - 1) / count * count, through: hi, by: count).map {
            let text = String($0 / 4 + 1)
            return (axis.x(origin + Double($0) * beat), text, Double(text.count) * 7)
        }
    }
    /// Draw-only phrase guides. A confirmed extension ends the previous grid
    /// before the drop and the post-drop grid starts afresh at C or E.
    func ghostMemories(duration:Double) -> [Double] {
        guard !missingMap, tempo == nil, duration.isFinite, duration > 0, duration < 86_400,
              (20...400).contains(bpm) else { return [] }
        let interval = 16 * bar, tolerance = 0.02 * bar
        let letters = CueLetters(Dictionary(cues.lazy.filter { $0.slot != "M" }.map { ($0.slot,$0.at) },uniquingKeysWith:{ a,_ in a }),bpm:bpm)
        func slot(_ role:String) -> Double? {
            let name = letters.letter(role)
            return cues.first { $0.slot == name && $0.at >= 0 && $0.at < duration }?.at
        }
        func before(_ drop:Double, build:String, prior:String) -> Double {
            guard let b = slot(build) else { return drop }
            let boundary = b + interval
            guard [1.0,2,4].contains(where: { abs(drop - boundary - $0*bar) < tolerance }) else { return drop }
            let memoryMatch = memory.contains { abs($0.at - boundary) < tolerance }
            let priorMatch = slot(prior).map { abs(b - $0 - interval) < tolerance } ?? false
            return memoryMatch || priorMatch ? boundary : drop
        }
        var output = [Double]()
        func add(_ t:Double) {
            guard t >= -0.001, t < duration - 0.001,
                  !cues.contains(where:{ abs($0.at - t) < tolerance }) else { return }
            output.append(max(0,t))
        }
        let c = slot("C"), e = slot("E")
        guard let firstDrop = c ?? e, let lastDrop = e ?? c, firstDrop <= lastDrop else { return [] }
        let intro = before(firstDrop,build:c == nil ? "D":"B",prior:c == nil ? "F":"A")
        for t in stride(from:intro,through:-0.001,by:-interval) { add(t) }
        if let c, let e {
            let boundary = before(e,build:"D",prior:"F")
            // Stay on C's phrase until the second build. Follow E backwards
            // across the build itself. Never squeeze in a short filler.
            let split = ["F","D"].compactMap(slot).filter {
                $0 > c && $0 < boundary &&
                (abs(boundary - $0 - interval) < tolerance || abs(boundary - $0 - 2*interval) < tolerance)
            }.min() ?? boundary
            if split > c {
                for t in stride(from:c + interval,through:split - interval + tolerance,by:interval) { add(t) }
                for t in stride(from:boundary,through:split - tolerance,by:-interval) { add(t) }
            }
        }
        for t in stride(from:lastDrop + interval,to:duration,by:interval) { add(t) }
        return output.sorted()
    }
    // Drawing and secondary-click hit tests must agree even when badges collide.
    func flags(axis: WaveAxis, side: Double, overview: Bool, standing: Bool = false) -> [(Cue, Double, Double)] {
        let hot = cues.filter { $0.slot != "M" }.sorted { $0.at < $1.at }
        var lastCenter = -side
        var output: [(Cue, Double, Double)] = []
        for (i, cue) in hot.enumerated() {
            let x = axis.x(cue.at)
            guard x >= 0, x <= axis.width else { continue }
            let right = axis.width-side/2-(overview ? Double(hot.count-i-1)*(side+1):0)
            let center = max(side/2,max(lastCenter+side+1,min(standing ? x+side/2 : x,right)))
            output.append((cue, x, center))
            lastCenter = center
        }
        return output
    }
}

// The Rust cache stores the exact PCM frame count, then 8:1 peak levels.
// Never scale bins to the catalog's rounded duration, even at the very last cue.
struct WaveBands {
    struct Level {
        let start, count: Int
        let rate: Double
    }
    struct Overall {
        static let columns = 1200
        let bins: Data
        let rate: Double
    }
    var data = Data()
    var levels = [Level]()
    var loud = 1.0
    var loudness: Loudness?
    private(set) var overall: Overall?
    var precise: Bool { levels.count > 1 }
    var sound: CueKernel.Sound? { levels.count > 2 ? .init(data: data, start: levels[2].start, count: levels[2].count, rate: levels[2].rate) : nil }

    func outline(_ analysis: String = "") -> Overall? {
        guard let fine = levels.first else { return nil }
        let level = levels.dropFirst(2).first ?? fine
        var bins = Data(count: Overall.columns * 3)
        let span = bins.withUnsafeMutableBytes { out in
            data.withUnsafeBytes { sound in
                readOverall(analysis.isEmpty ? nil : analysis, Double(fine.count) / fine.rate, sound.bindMemory(to: UInt8.self).baseAddress! + level.start,
                            level.count, out.bindMemory(to: UInt8.self).baseAddress!)
            }
        }
        return span > 0 ? Overall(bins: bins, rate: Double(Overall.columns) / span) : nil
    }
    func outlined(_ analysis: String) -> Self {
        var next = self
        next.overall = outline(analysis)
        return next
    }

    // Single producer limits decode + temporary storage when four tracks load together.
    // Keep only recent envelopes in memory and invalidate on size/date changes.
    private final class Envelope: @unchecked Sendable {
        let value: WaveBands
        init(_ value: WaveBands) { self.value = value }
    }
    private static let cache: NSCache<NSString, Envelope> = {
        let store = NSCache<NSString, Envelope>()
        store.totalCostLimit = 64 * 1024 * 1024
        return store
    }()
    static let queue = DispatchQueue(label: "nu.studio.waveform", qos: .userInitiated)
    static let long = DispatchQueue(label: "nu.studio.waveform.long", qos: .userInitiated)
    #if STUDIO_PLAYER_TESTS
    static func forget() { cache.removeAllObjects() }
    #endif
    static func build(_ url: URL, stopped: () -> Bool = { false }) throws -> Self {
        let stamp = try url.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey])
        let key = "\(url.path)\n\(stamp.fileSize ?? -1)\n\(stamp.contentModificationDate?.timeIntervalSince1970 ?? 0)" as NSString
        if let cached = cache.object(forKey: key) { return cached.value }
        let file = try AVAudioFile(forReading: url)
        let rate = file.processingFormat.sampleRate
        let frameCount = Int(file.length)
        if var value = PlainSound(file)?.bands() {
            value.loudness = Loudness.known(url)
            cache.setObject(Envelope(value), forKey: key, cost: value.data.count)
            return value
        }
        guard let block = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 32_768),
              let channels = block.floatChannelData, let fed = bandsOpen(frameCount, rate) else { throw CocoaError(.fileReadUnsupportedScheme) }
        let known = Loudness.known(url), meter = known == nil ? Loudness.Meter(rate) : nil
        let right = channels[file.processingFormat.channelCount == 1 ? 0 : 1]
        var open = true, offset = 0
        defer { if open { _ = bandsDone(fed, nil, 0, nil) } }
        while offset < frameCount {
            guard !stopped() else { throw CancellationError() }
            try file.read(into: block, frameCount: AVAudioFrameCount(min(32_768, frameCount - offset)))
            let n = Int(block.frameLength)
            guard n > 0, bandsFeed(fed, channels[0], right, n) else { throw CocoaError(.fileReadCorruptFile) }
            meter?.feed(channels[0], right, n)
            offset += n
        }
        var loud = Float(0)
        open = false
        guard var value = make(frameCount, rate, { bandsDone(fed, $0, $1, &loud) }) else { throw CocoaError(.fileReadCorruptFile) }
        value.loud = max(0.001, Double(loud))
        value.loudness = known ?? meter?.finish(url)
        cache.setObject(Envelope(value), forKey: key, cost: value.data.count)
        return value
    }
    static func build(_ pcm: [Float], _ rate: Double) -> Self? {
        var value = make(pcm.count, rate) { computeDeckBands(pcm, pcm.count, rate, $0, $1) }
        value?.loud = max(0.001, Double(vDSP.maximumMagnitude(pcm)))
        return value
    }
    static func make(_ frames: Int, _ rate: Double, _ fill: (UnsafeMutablePointer<UInt8>, Int) -> Int) -> Self? {
        var bytes = Data(count: bandSize(frames))
        let written = bytes.withUnsafeMutableBytes { fill($0.bindMemory(to: UInt8.self).baseAddress!, $0.count) }
        guard written > 8, written <= bytes.count else { return nil }
        bytes.count = written
        return parse(bytes, duration: Double(frames) / rate, sampleRate: rate)
    }
    static func parse(_ bytes:Data, duration:Double, sampleRate:Double) -> Self? {
        guard bytes.count > 8 else { return nil }
        let frames = bytes.withUnsafeBytes { UInt64(littleEndian:$0.loadUnaligned(as:UInt64.self)) }
        guard frames > 0, frames < 1 << 40, abs(Double(frames)/sampleRate-duration)<0.001 else { return nil }
        let step = bandStep(Int(frames))
        guard frames <= UInt64(bytes.count) * UInt64(step) else { return nil }
        var n = (Int(frames)+step-1)/step, start = 8, rate = sampleRate / Double(step)
        var levels = [Level]()
        while true {
            levels.append(Level(start:start,count:n,rate:rate))
            start += n*3
            if n == 1 { break }
            n = (n+7)/8
            rate /= 8
        }
        guard start == bytes.count else { return nil }
        return Self(data:bytes,levels:levels)
    }
}

// All values are in seconds and logical points. No rounding to the grid or to a sample bucket.
struct WaveAxis: Equatable {
    let start, span, width: Double
    var scale: Double { width/span }
    func x(_ seconds:Double) -> Double { (seconds-start)*scale }
    func seconds(_ x:Double) -> Double { start+x/scale }
    static let head = 0.5
    static func viewport(_ time:Double, span:Double, width:Double) -> Self {
        Self(start:time-head*span,span:span,width:width)
    }
    func tile(overview:Bool, pixels:Double) -> Self {
        // A playback tick skips a whole screen at this resolution. Never produce
        // two screens of high-resolution PCM when the spare half cannot be reused.
        guard !overview, span >= 0.02 else { return self }
        // A quarter screen for reversing and three quarters for playback ahead.
        let left = floor((start-span*0.25)*scale*pixels)/(scale*pixels)
        return Self(start:left,span:span*2,width:width*2)
    }
    func contains(_ view:Self) -> Bool {
        start <= view.start && start+span >= view.start+view.span
    }
}

// Native AVFoundation reads at the source frame rate. Reuse a short decoded window
// while zooming or scrolling, separately from the player's streaming file handle.
final class SampleDetail {
    private var file: AVAudioFile?
    private var buffer: AVAudioPCMBuffer?
    private var first: Int64 = 0
    private(set) var loads = 0
    struct Window {
        let buffer: AVAudioPCMBuffer
        let first, lo, hi: Int64
        let rate: Double
    }
    static let columns = 4410.0
    static func shows(_ axis:WaveAxis, _ pixels:Double) -> Bool {
        axis.span <= 0.375 || axis.span <= 1.2 && axis.scale*pixels > 1.5*columns
    }
    func window(_ path:String, axis:WaveAxis, pixels:Double = 2) -> Window? {
        guard Self.shows(axis,pixels) else { return nil }
        let url = URL(fileURLWithPath:path)
        if file?.url != url {
            buffer = nil
            file = try? AVAudioFile(forReading:url)
        }
        guard let file else { return nil }
        let rate = file.processingFormat.sampleRate
        let lo = max(0,Int64(floor(axis.start*rate))-1)
        let hi = min(file.length,Int64(ceil((axis.start+axis.span)*rate))+2)
        guard hi>lo else { return nil }
        if buffer==nil || first>lo || first+Int64(buffer?.frameLength ?? 0)<hi {
            first = max(0,lo-Int64(rate/5))
            let count = AVAudioFrameCount(min(file.length-first,max(Int64(rate),hi-first+Int64(rate/5))))
            guard let next = AVAudioPCMBuffer(pcmFormat:file.processingFormat,frameCapacity:count) else { return nil }
            buffer = nil
            file.framePosition = first
            do { try file.read(into:next,frameCount:count) } catch { return nil }
            buffer = next
            loads += 1
        }
        guard let buffer, first+Int64(buffer.frameLength) >= hi else { return nil }
        return Window(buffer:buffer,first:first,lo:lo,hi:hi,rate:rate)
    }
    @MainActor func trace(_ path:String, axis:WaveAxis, height:Double, pixels:Double = 2, stems:StemDeck? = nil) -> [CGPath] {
        guard let detail = window(path,axis:axis,pixels:pixels), let channels = detail.buffer.floatChannelData else { return [] }
        let bent = stems?.bent(detail)
        let (first,lo,hi,rate) = (detail.first,detail.lo,detail.hi,detail.rate)
        let n = min(2,Int(detail.buffer.format.channelCount))
        let lane = (height-42)/Double(n)
        var paths = [CGPath]()
        for channel in 0..<n {
            let mid = height-25-lane*(Double(channel)+0.5)
            let path = CGMutablePath()
            let values = channels[channel]
            for j in lo..<hi {
                let value = Double(bent.map { $0[channel][Int(j-lo)] } ?? values[Int(j-first)])
                let pt = CGPoint(x:axis.x(Double(j)/rate),y:mid+min(1,max(-1,value))*lane*0.47)
                if j==lo { path.move(to:pt) } else { path.addLine(to:pt) }
            }
            paths.append(path)
        }
        return paths
    }
}

// Rasterize only at a cache miss. Use the same origin for beat ticks, audio and both cue types.
enum DeckPaint {
    static let pink = CGColor(colorSpace:space,components:[1,0.18,0.66,1])!
    static let blue = color(0x305aff), memoryBlue = color(0x0050f8)
    static let trace = CGColor(colorSpace:space,components:[0.29,0.68,1,1])!
    static let space = CGColorSpace(name:CGColorSpace.sRGB)!
    static func color(_ rgb:UInt32) -> CGColor {
        CGColor(colorSpace:space,components:[16,8,0].map { CGFloat(rgb >> $0 & 255)/255 } + [1])!
    }
    static func light(_ color:CGColor) -> Bool {
        let linear = (color.components ?? []).prefix(3).map { $0 <= 0.04045 ? $0/12.92 : pow(($0+0.055)/1.055,2.4) }
        return zip(linear,[0.2126,0.7152,0.0722]).reduce(0) { $0+$1.0*$1.1 } > 0.179
    }
    static func head(_ x:Double, height:Double, overview:Bool) -> [CGRect] {
        let line = overview ? 2.75 : 2.25, h = max(0,height-(overview ? 16 : 19))
        return [CGRect(x:x-line/2-1.25,y:0,width:line+2.5,height:h),
                CGRect(x:x-line/2,y:0,width:line,height:h),
                CGRect(x:x-4.5,y:overview ? 0 : 1,width:9,height:3)]
    }
    static let foot = 8.0, tall = 54.0
    static func badge(_ height:Double, overview:Bool) -> Double { overview || height < 65 ? 14:17 }
    static func inset(_ height:Double) -> Double { min(17,height*0.175) }
    static let markerRatio = 0.7
    static func marker(_ x:Double,_ y:Double,_ width:Double,_ height:Double) -> CGPath {
        let path = CGMutablePath()
        path.addLines(between:[CGPoint(x:x-width/2,y:y),CGPoint(x:x+width/2,y:y),CGPoint(x:x,y:y+height)])
        path.closeSubpath()
        return path
    }
    static func image(bands:WaveBands, axis:WaveAxis, height:Double, pixels:Double,
                      version:StudioGrid, overview:Bool, shape:WaveShape = .full, traces:[CGPath] = [],
                      ghosts:Bool = false, duration:Double = .infinity, stems:StemLook? = nil, tones:[WaveTone] = []) -> CGImage? {
        let width = Int(ceil(axis.width*pixels)), rows = Int(ceil(height*pixels))
        guard let g = canvas(width,rows) else { return nil }
        draw(g,bands:bands,axis:axis,height:height,version:version,overview:overview,shape:shape,traces:traces,ghosts:ghosts,duration:duration,stems:stems,tones:tones)
        return g.makeImage()
    }
    private static func canvas(_ width:Int, _ rows:Int, _ memory:IOSurface? = nil) -> CGContext? {
        guard width > 0, rows > 0, width <= 16384, rows <= 2048 else { return nil }
        return CGContext(data:memory?.baseAddress,width:width,height:rows,bitsPerComponent:8,bytesPerRow:memory?.bytesPerRow ?? 0,
                         space:space,bitmapInfo:CGImageAlphaInfo.noneSkipLast.rawValue)
    }
    private static let tag = space.copyPropertyList()
    static func surface(bands:WaveBands, axis:WaveAxis, height:Double, pixels:Double,
                        version:StudioGrid, overview:Bool, shape:WaveShape, traces:[CGPath],
                        ghosts:Bool, duration:Double, stems:StemLook? = nil, tones:[WaveTone] = []) -> IOSurface? {
        let width = Int(ceil(axis.width*pixels)), rows = Int(ceil(height*pixels))
        guard let tag, width > 0, rows > 0, width <= 16384, rows <= 2048,
              let memory = IOSurface(properties:[.width:width,.height:rows,.bytesPerElement:4,.pixelFormat:kCVPixelFormatType_32RGBA]) else { return nil }
        memory.setAttachment(tag,forKey:kIOSurfaceColorSpace as String)
        guard memory.lock(options:[],seed:nil) == KERN_SUCCESS else { return nil }
        defer { memory.unlock(options:[],seed:nil) }
        guard let g = canvas(width,rows,memory) else { return nil }
        var black:UInt32 = 0xff000000
        memset_pattern4(memory.baseAddress,&black,memory.bytesPerRow*rows)
        draw(g,bands:bands,axis:axis,height:height,version:version,overview:overview,shape:shape,traces:traces,ghosts:ghosts,duration:duration,stems:stems,tones:tones)
        return memory
    }
    private static func draw(_ g:CGContext, bands:WaveBands, axis:WaveAxis, height:Double,
                             version:StudioGrid, overview:Bool, shape:WaveShape, traces:[CGPath],
                             ghosts:Bool, duration:Double, stems:StemLook?, tones:[WaveTone]) {
        let width = g.width, rows = g.height
        // Handle non-integral point widths without scaling the cue coordinates.
        let px = Double(width)/axis.width
        g.scaleBy(x:px, y:Double(rows)/height)
        let badge = badge(height,overview:overview), standing = overview && shape == .half
        let mid = overview ? (height-16)/2 : height/2
        let inset = overview ? 2 : inset(height), top = height-badge-(standing ? 1 : 5)
        let foot = standing ? Self.foot : mid, ground = overview ? 0.0 : 14
        let unit = max(1,standing ? top-foot : mid-inset)*Double(rows)/height/(standing ? Self.tall : 255)
        if !traces.isEmpty {
            g.setFillColor(CGColor(gray:0,alpha:1))
            g.fill(CGRect(x:0,y:0,width:axis.width,height:height))
            g.setLineWidth(1)
            for (index,path) in traces.enumerated() {
                let ink = index==0 ? CGColor(gray:0.94,alpha:1):trace
                if axis.scale < 88000 {
                    // Rasterize high-density PCM as per-pixel extrema. Stroking
                    // thousands of overlapping segments is quadratic in Quartz.
                    g.setFillColor(ink)
                    var prev = CGPoint.zero
                    var col = -1
                    var low = 0.0, high = 0.0
                    func flush() {
                        guard col >= 0 && col < width else { return }
                        g.fill(CGRect(x:Double(col)/px,y:low-0.4,width:1/px,height:high-low+0.8))
                    }
                    path.applyWithBlock { e in
                        let pt = e.pointee.points[0]
                        if e.pointee.type == .moveToPoint { prev = pt }
                        let left = Int(floor(prev.x*px)), right = Int(floor(pt.x*px))
                        for x in left...right {
                            if x != col {
                                flush()
                                col = x
                                low = prev.y
                                high = low
                            }
                            low = min(low,pt.y)
                            high = max(high,pt.y)
                        }
                        prev = pt
                    }
                    flush()
                    continue
                }
                if axis.scale>250000 {
                    // Keep sample points separate from the continuous audio stroke.
                    g.setFillColor(ink)
                    path.applyWithBlock { element in
                        let p = element.pointee.points[0]
                        g.fill(CGRect(x:p.x-1.5,y:p.y-1.5,width:3,height:3))
                    }
                }
                g.setStrokeColor(ink)
                g.addPath(path)
                g.strokePath()
            }
        } else if let raw = g.data {
            func paint(_ data:Data, _ start:Int, _ count:Int, _ rate:Double) {
                var raster = WaveRaster(stride:g.bytesPerRow/4,width:width,rows:rows,
                                        foot:Int((foot*Double(rows)/height).rounded()),
                                        unit:unit,base:axis.start*rate,step:rate/(axis.scale*px),rate:rate,mirrored:!standing)
                let pixels = raw.bindMemory(to:UInt32.self,capacity:raster.stride*rows)
                data.withUnsafeBytes {
                    let bins = $0.bindMemory(to:UInt8.self).baseAddress! + start
                    if let stems, stems.book.paint(pixels,&raster,bins,count,wide:stems.book.rate/rate,soft:standing,stems.levels) { return }
                    _ = paintWave(pixels,&raster,bins,count)
                }
            }
            if standing {
                if let whole = bands.overall ?? bands.outline() { paint(whole.bins,0,WaveBands.Overall.columns,whole.rate) }
            } else if let level = bands.levels.last(where:{ $0.rate >= axis.scale*px*(overview ? 1 : 2) }) ?? bands.levels.first {
                paint(bands.data,level.start,level.count,level.rate)
            }
            if !tones.isEmpty {
                let spans = tones.map { ToneSpan(from:UInt32(min(Double(width),max(0,(axis.x($0.at)*px).rounded()))),rgb:$0.rgb) }, stride = g.bytesPerRow/4
                _ = paintTones(raw.bindMemory(to:UInt32.self,capacity:stride*rows),stride,width,rows,spans,spans.count)
            }
        }
        func rect(_ x:Double,_ y:Double,_ w:Double,_ h:Double,_ color:CGColor) {
            g.setFillColor(color)
            g.fill(CGRect(x:x-w/2,y:y,width:w,height:h))
        }
        func label(_ text:String,_ x:Double,_ y:Double,_ color:CGColor, bold:Bool=false) {
            let font = NSFont.systemFont(ofSize:bold ? round(badge*0.78):11,weight:bold ? .bold : .medium)
            let line = CTLineCreateWithAttributedString(NSAttributedString(string:text,attributes:[
                .font:font, .foregroundColor:NSColor(cgColor:color)!]))
            g.textPosition = CGPoint(x:x-CTLineGetTypographicBounds(line,nil,nil,nil)/2,y:y)
            CTLineDraw(line,g)
        }
        rect(axis.width/2,standing ? foot-1 : mid,axis.width,0.5,CGColor(gray:1,alpha:0.30))
        func etch(_ x:Double,_ y:Double,_ h:Double, cut:Double, lift:Double, width:Double = 0.5, halo:Double = 0) {
            let dots = max(1,(width*px).rounded())
            let line = CGRect(x:(x*px-dots/2).rounded()/px,y:y,width:dots/px,height:h)
            g.setFillColor(CGColor(gray:0,alpha:cut))
            g.fill(line.insetBy(dx:-(halo*px).rounded(.down)/px,dy:0))
            g.setBlendMode(.lighten)
            g.setFillColor(CGColor(gray:lift,alpha:1))
            g.fill(line)
            g.setBlendMode(.normal)
        }
        if !overview && !version.missingMap {
            let beat = version.bar/4, gap = beat*axis.scale
            let step = [1,4,16,64].first { Double($0)*gap >= 9 } ?? 256
            let end = bands.levels.first.map { Double($0.count)/$0.rate } ?? .infinity
            let lo = max(0,Int(floor((axis.start-version.origin)/beat)))
            let hi = Int(floor((min(axis.start+axis.span,end)-version.origin)/beat))
            func ticks(_ x:Double,_ size:Double,_ lift:Double,_ width:Double) {
                etch(x,inset-size,size,cut:0,lift:lift,width:width)
                etch(x,height-inset,size,cut:0,lift:lift,width:width)
            }
            func line(_ k: Int, _ at: Double) {
                let x = axis.x(at), phrase = k%(step*16) == 0
                if k%(step*4) == 0 {
                    etch(x,inset,height-2*inset,cut:0.85,lift:phrase ? 0.76 : 0.58,width:phrase ? 1 : 0.5)
                    ticks(x,8,phrase ? 0.96 : 0.8,1)
                } else { ticks(x,4,0.5,1) }
            }
            if let tempo = version.tempo {
                for mark in tempo.lines(from:axis.start,to:min(axis.start+axis.span,end),step:step) where mark.at >= 0 {
                    line(mark.number, mark.at)
                }
            } else {
                for k in stride(from:(lo+step-1)/step*step,through:hi,by:step) { line(k, version.origin + Double(k)*beat) }
            }
            for (x,text,wide) in version.numbers(axis:axis,end:end) {
                etch(x,2,inset-2,cut:0,lift:0.8,width:1)
                label(text,x + 6 + wide/2,2,CGColor(gray:0.75,alpha:1))
            }
        }
        let black = CGColor(gray:0,alpha:1)
        func flag(_ x:Double, _ y:Double, _ width:Double, _ height:Double, _ ink:CGColor) {
            let path = marker(x,y,width,height)
            g.setLineWidth(2)
            g.setStrokeColor(black)
            g.addPath(path)
            g.strokePath()
            g.setFillColor(ink)
            g.addPath(path)
            g.fillPath()
        }
        if overview && ghosts {
            let flags = version.flags(axis:axis,side:badge,overview:true,standing:standing)
            let reach = standing ? 8.5 : 12
            let occupied = version.cues.map { axis.x($0.at) + (standing && $0.slot == "M" ? 6.5 : 0) } + flags.map { $0.2 }
            var previous = -20.0
            for t in version.ghostMemories(duration:duration) {
                let x = axis.x(t)
                if x < 4 || x > axis.width-4 || x-previous < 9 || occupied.contains(where:{ abs(x-$0) < reach }) { continue }
                previous = x
                if !standing { etch(x,2,top-1,cut:0.66,lift:0.3,width:1) }
                etch(x,top+1,4,cut:0,lift:0.75,width:1.5)
            }
        }
        draw(g,loops:version.loops,axis:axis,floor:standing ? foot:ground,top:top,overview:overview,px:px)
        let memories = version.memory
        for (i,q) in memories.enumerated() {
            let x = axis.x(q.at)
            if x < -12 || x > axis.width+12 { continue }
            let color = q.ink
            let gapL = i==0 ? 100 : x-axis.x(memories[i-1].at)
            let gapR = i+1==memories.count ? 100 : axis.x(memories[i+1].at)-x
            let w = max(3,min(standing ? 13 : badge,min(gapL,gapR)-1))
            if standing { flag(x,top+12,w,-12,color); continue }
            let bottom = ground, tall = badge*markerRatio
            rect(x,bottom,light(color) ? 4:5,top-bottom,black)
            rect(x,bottom,light(color) ? 1.5:2,top-bottom,color)
            flag(x,top,w,-tall,color)
            if !overview { flag(x,bottom,w,tall,color) }
        }
        for (q, x, center) in version.flags(axis: axis, side: badge, overview: overview, standing: standing) {
            let ink = q.ink
            // Keep badges readable and leave the pin at the source frame.
            let y = height-badge-1
            if standing {
                rect(center,y,badge+2,badge,black)
                if center != x+badge/2 { rect(x,y,1.5,3,ink) }
            } else if center == x {
                rect(x,y-4,4,4,black)
                rect(x,y-4,1.5,4,ink)
            }
            else {
                g.setLineWidth(1.5)
                g.setStrokeColor(ink)
                g.move(to:CGPoint(x:center,y:y))
                g.addLine(to:CGPoint(x:x,y:y-4))
                g.strokePath()
            }
            rect(center,y,badge,badge,ink)
            label(q.slot,center,y+badge*0.22,black,bold:true)
        }
    }
}

struct WaveSurface: NSViewRepresentable {
    let session: Deck
    let revision: Int
    let span: Double
    let overview: Bool
    var ghosts = false
    var above: LaneTie?, below: LaneTie?
    @AppStorage(WaveShape.key) var shape = WaveShape.standard
    @AppStorage(WaveTone.key) var colored = false
    let activate: () -> Void
    func makeNSView(context:Context) -> DeckStrip { DeckStrip() }
    func updateNSView(_ view: DeckStrip, context:Context) { view.attach(self) }
    static func dismantleNSView(_ view: DeckStrip, coordinator: ()) { view.detach() }
}

@MainActor
final class DeckStrip: NSView {
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event:NSEvent?) -> Bool { true }
    private let strip = CALayer(), head = CALayer()
    private let outline = CALayer(), foot = CALayer()
    private let cue = CALayer(), cueFlag = CAShapeLayer(), loop = CALayer()
    private let bond = LaneBond(), stem = CALayer(), core = CALayer()
    private let hand = LoopHandLayer()
    private var looped: Range<Double>?, marks = LoopMarks()
    private var flagTip: CGFloat = -1
    private var link: AnyCancellable?, zoomed: AnyCancellable?, slips: AnyCancellable?, marking: AnyCancellable?
    private let under = SlipLine()
    private let samples = SampleDetail()
    private let shader = StemShader()
    private var shaded: AnyCancellable?
    private var input: WaveSurface?
    private(set) var shape = WaveShape.standard
    private var colored: Bool?
    private(set) var tile: WaveAxis?
    private(set) var renders = 0
    private var size = CGSize.zero, pixelScale = 0.0, span = 0.0
    private var downX = 0.0, lastX = 0.0, dragged = false
    private var downAxis: WaveAxis?
    private var scrollIsZoom: Bool?
    override init(frame:NSRect) {
        super.init(frame:frame)
        wantsLayer = true
        layer?.masksToBounds = true
        for part in [strip,bond,loop,cue,hand,under,outline,stem,head,foot,cueFlag] {
            part.anchorPoint = .zero
            layer?.addSublayer(part)
        }
        let white = CGColor(gray:1,alpha:1)
        outline.backgroundColor = CGColor(gray:0,alpha:0.86)
        head.backgroundColor = white
        stem.backgroundColor = outline.backgroundColor
        core.backgroundColor = white
        stem.opacity = 0
        stem.addSublayer(core)
        foot.backgroundColor = white
        foot.cornerRadius = 1.5
        cue.backgroundColor = white
        loop.backgroundColor = CGColor(gray:1,alpha:0.15)
        loop.borderColor = CGColor(gray:0.96,alpha:1)
        loop.borderWidth = 1
        loop.cornerRadius = 3
        loop.cornerCurve = .continuous
        cueFlag.fillColor = white
        cueFlag.strokeColor = CGColor(gray:0,alpha:1)
        cueFlag.lineWidth = 1
        cueFlag.bounds = CGRect(x:0,y:0,width:14,height:11)
        for line in [foot,cue] {
            line.shadowOpacity = 1
            line.shadowOffset = .zero
            line.shadowRadius = 1
        }
    }
    required init?(coder:NSCoder) { fatalError() }
    func attach(_ next: WaveSurface) {
        let connect = input?.session !== next.session
        if connect || input?.revision != next.revision || input?.overview != next.overview ||
            input?.ghosts != next.ghosts || (shape != next.shape && next.overview) || colored != next.colored {
            tile = nil
        }
        if !connect, colored != next.colored {
            let turn = CATransition()
            turn.duration = 0.18
            strip.add(turn,forKey:"tones")
        }
        let tied = input?.above != next.above || input?.below != next.below
        if shape != next.shape { flagTip = -1 }
        input = next
        shape = next.shape
        colored = next.colored
        if tied { weld() }
        if connect {
            zoomed = next.overview ? nil : next.session.zooms.sink { [weak self] in self?.needsLayout = true }
            shaded = next.session.stems.looks.sink { [weak self] in self?.reshade() }
            link = next.session.clock.times.combineLatest(next.session.cueTimes,next.session.$loopRange)
                .sink { [weak self, clock = next.session.clock] t,_,range in
                    guard let self else { return }
                    self.looped = range
                    self.move(to:self.input?.overview == false ? t + clock.slip : t)
                }
            slips = next.session.clock.under.sink { [weak self] in self?.trail($0) }
            marking = next.session.handLoop.marks.sink { [weak self] in
                guard let self else { return }
                marks = $0
                if let input { move(to:place(input)) }
            }
        } else {
            move(to: place(next))
        }
    }
    private func place(_ input: WaveSurface) -> Double { input.overview ? input.session.position : input.session.shown }
    func detach() { if downAxis != nil { input?.session.drop() }; link = nil; zoomed = nil; slips = nil; shaded = nil; marking = nil; input = nil; strip.contents = nil; tile = nil }
    override func layout() {
        super.layout()
        if let input { move(to:place(input)) }
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsLayout = true
    }
    private func viewport(_ time: Double) -> WaveAxis? {
        guard let input, input.session.duration > 0, bounds.width>1, bounds.height>12 else { return nil }
        if input.overview { return WaveAxis(start:0,span:input.session.duration,width:bounds.width) }
        return WaveAxis.viewport(time,span:input.session.span,width:bounds.width)
    }
    func move(to time:Double) {
        guard let input, let view = viewport(time) else { return }
        // Keep the cache bounded even on a very wide multi-display window.
        let px = min(window?.backingScaleFactor ?? 2, 8191 / bounds.width)
        let overview = input.overview, standing = overview && shape == .half
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if size != bounds.size || pixelScale != px || span != view.span || tile?.contains(view) != true {
            size = bounds.size
            span = view.span
            pixelScale = px
            let axis = view.tile(overview:overview,pixels:px)
            tile = axis
            strip.contentsScale = px
            strip.bounds = CGRect(x:0,y:0,width:axis.width,height:size.height)
            let path = input.session.path
            autoreleasepool {
                let deck = input.session, grid = deck.grid, look = deck.stems.look, tones = colored == true ? grid.tones : []
                let traces = overview ? [] : samples.trace(path,axis:axis,height:size.height,pixels:px,stems:look == nil ? nil : deck.stems)
                strip.contents = DeckPaint.surface(bands:deck.bands,axis:axis,height:size.height,pixels:px,version:grid,overview:overview,
                                                   shape:shape,traces:traces,ghosts:input.ghosts,duration:deck.duration,stems:look,tones:tones)
                    ?? DeckPaint.image(bands:deck.bands,axis:axis,height:size.height,pixels:px,version:grid,overview:overview,
                                       shape:shape,traces:traces,ghosts:input.ghosts,duration:deck.duration,stems:look,tones:tones)
                if deck.stems.gliding { reshade() }
            }
            if input.above != nil || input.below != nil { bond.draw(input,axis,size.height,px) } else { bond.removeAnimation(forKey:"fade") }
            renders += 1
        }
        guard let tile else { return }
        strip.position = CGPoint(x:view.x(tile.start),y:0)
        bond.position = strip.position
        // Leave the colored flags and labels visible when the head is on a cue.
        let cueX = view.x(input.session.cueTimes.value)
        let headX = view.x(time)
        let barHeight = size.height-(overview ? 19:23)
        cueFlag.isHidden = cueX < 0 || cueX > size.width
        if !cueFlag.isHidden {
            // Keep the base inside at 00:00 and at the end. The tip stays on the sample.
            let wide = standing ? 10.0 : 14, tall = standing ? 6.0 : 11
            let base = max(0,min(size.width-wide,cueX-wide/2))
            let tip = min(wide,max(0,cueX-base))
            if abs(tip-flagTip) > 0.000001 {
                flagTip = tip
                let flag = CGMutablePath()
                flag.move(to:.zero)
                flag.addLine(to:CGPoint(x:tip,y:tall))
                flag.addLine(to:CGPoint(x:wide,y:0))
                flag.closeSubpath()
                cueFlag.path = flag
            }
            cueFlag.position = CGPoint(x:base,y:standing ? 0 : 1)
        }
        cue.isHidden = standing || cueFlag.isHidden || abs(cueX-headX)<1.5
        cue.frame = CGRect(x:cueX-0.75,y:8,width:1.5,height:max(0,barHeight-8))
        let bottom = standing ? DeckPaint.foot-1 : overview ? 1 : 13, top = size.height-(standing ? 15 : overview || size.height < 65 ? 18 : 21)
        if let looped, looped.lowerBound < view.start+view.span, looped.upperBound > view.start {
            let left = view.x(looped.lowerBound)-1, right = view.x(looped.upperBound)+1, spare = max(0,((overview ? 11.0 : 4)-(right-left))/2)
            let from = max(-8,left-spare), to = min(size.width+8,right+spare)
            loop.frame = CGRect(x:from,y:bottom,width:max(0,to-from),height:max(0,top-bottom))
            loop.isHidden = false
        } else { loop.isHidden = true }
        hand.show(marks,view,box:looped == nil ? nil : loop.isHidden ? .null : loop.frame,head:headX,from:bottom,to:top,overview:overview)
        for (part,frame) in zip([outline,head,foot],DeckPaint.head(headX,height:size.height,overview:overview)) { part.frame = frame }
        if !overview {
            let edge = outline.frame
            stem.frame = CGRect(x:edge.minX,y:edge.maxY,width:edge.width,height:size.height-edge.maxY)
            core.frame = stem.bounds.insetBy(dx:1.25,dy:0)
            stem.isHidden = bond.covers(headX-view.x(tile.start))
        }
        trail(input.session.clock.under.value)
    }
    private func trail(_ t: Double?) {
        guard let input, let t, let view = viewport(place(input)) else { return under.show(nil,from:0,to:0,within:0) }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        under.show(view.x(t),from:input.overview ? 0 : 13,to:size.height-(input.overview ? 15 : 21),within:size.width)
        CATransaction.commit()
    }
    private func reshade() {
        guard let input, let axis = tile, size.height > 0, input.session.loaded else { return }
        let deck = input.session, height = size.height, look = deck.stems.look
        let traces = input.overview ? [] : samples.trace(deck.path,axis:axis,height:height,pixels:pixelScale,stems:look == nil ? nil : deck.stems)
        let grid = deck.grid
        let scene = StemShader.Scene(bands:deck.bands,axis:axis,height:height,pixels:pixelScale,grid:grid,overview:input.overview,
                                     shape:shape,traces:traces,ghosts:input.ghosts,duration:deck.duration,look:look,tones:colored == true ? grid.tones : [])
        shader.paint(scene,again:{ [weak self] in self?.reshade() }) { [weak self, weak deck] surface in
            guard let self, let deck, self.input?.session === deck, tile == axis, size.height == height else { return }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            strip.contents = surface
            CATransaction.commit()
            if look != nil || deck.stems.look != nil, deck.stems.gliding || look?.levels != deck.stems.look?.levels { reshade() }
        }
    }
    private func weld() {
        guard let input else { return }
        let joined = input.above != nil || input.below != nil
        if joined, let tile, size.height > 0 { bond.draw(input,tile,size.height,pixelScale) }
        bond.fade(to:joined ? 1 : 0)
        stem.fade(to:input.above == nil ? 0 : 1)
        foot.fade(to:input.below == nil ? 1 : 0)
    }

    // Draw from exactly the same cache when macOS requests an offscreen PDF or snapshot.
    override func draw(_ dirtyRect:NSRect) {
        guard let context = NSGraphicsContext.current, !context.isDrawingToScreen else { return }
        strip.superlayer?.sublayers?.forEach {
            guard !$0.isHidden, $0.opacity > 0 else { return }
            let cg = context.cgContext
            cg.saveGState()
            cg.translateBy(x:$0.frame.minX,y:$0.frame.minY)
            $0.render(in:cg)
            cg.restoreGState()
        }
    }
    private func seek(_ t:Double) {
        guard let session = input?.session else { return }
        session.seek(t)
    }
    private func step(_ beats:Double) -> Bool {
        guard let input, input.session.loaded, input.session.duration > 0 else { return false }
        input.activate()
        input.session.jump(beats)
        NSAccessibility.post(element:self,notification:.valueChanged)
        return true
    }
    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .slider }
    override func accessibilityLabel() -> String? { input.map { WaveWords.label($0.session.number,overview:$0.overview) } }
    override func accessibilityHelp() -> String? { input.map { WaveWords.help(overview:$0.overview) } }
    override func accessibilityValue() -> Any? { input.map { WaveWords.place($0.session.position,of:$0.session.duration) } }
    override func accessibilityValueDescription() -> String? { accessibilityValue() as? String }
    override func accessibilityPerformIncrement() -> Bool { step(4) }
    override func accessibilityPerformDecrement() -> Bool { step(-4) }
    override func rightMouseDown(with event: NSEvent) {
        guard let input, let tile else { return }
        let p = convert(event.locationInWindow, from:nil)
        let x = p.x - strip.position.x
        let side = DeckPaint.badge(bounds.height, overview:input.overview)
        let badge = p.y >= bounds.height - side - 3
        let standing = input.overview && shape == .half
        let candidates = input.session.grid.flags(axis:tile, side:side, overview:input.overview, standing:standing)
        func distance(_ q: (StudioGrid.Cue, Double, Double)) -> Double { abs(x - (badge ? q.2 : q.1)) }
        let nearest = candidates.min(by: { distance($0) < distance($1) }).flatMap { distance($0) <= (badge ? side / 2 + 1 : 5) ? $0 : nil }
        let flag = side * DeckPaint.markerRatio * 0.6
        let flagged = !badge && !standing && (p.y >= bounds.height - side - 5 - flag || !input.overview && p.y <= 14 + flag)
        let marks = (input.session.memory + [input.session.freeActive?.at].compactMap { $0 }).map { (at: $0, off: abs(x - tile.x($0))) }
        if flagged || nearest == nil, let mark = marks.min(by: { $0.off < $1.off }), mark.off <= (flagged || badge ? side / 2 + 1 : 5) {
            window?.makeFirstResponder(nil)
            input.activate()
            input.session.editingMemory = mark.at
            input.session.showMemory = true
            return
        }
        guard let nearest else { return }
        window?.makeFirstResponder(nil)
        input.activate()
        input.session.edit(pad:nearest.0.slot)
    }
    override func mouseDown(with event:NSEvent) {
        if event.modifierFlags.contains(.control) { rightMouseDown(with:event); return }
        input?.activate(); window?.makeFirstResponder(nil)
        guard let input else { return }
        downX = convert(event.locationInWindow,from:nil).x
        lastX = downX
        downAxis = viewport(place(input))
        dragged = false
        if input.overview, let downAxis { seek(downAxis.seconds(downX)) }
    }
    override func mouseDragged(with event:NSEvent) {
        guard let input, let downAxis else { return }
        let x = convert(event.locationInWindow,from:nil).x
        guard dragged || abs(x-downX) > 2 else { return }
        dragged = true
        if input.overview { seek(downAxis.seconds(x)) }
        else { input.session.drag(by:(lastX-x)/downAxis.scale*(event.modifierFlags.contains(.shift) ? 0.2 : 1)) }
        lastX = x
    }
    override func mouseUp(with event:NSEvent) {
        defer { downAxis = nil }
        guard let input, let downAxis, !input.overview else { return }
        if dragged { input.session.drop() } else { seek(downAxis.seconds(downX)) }
    }
    override func magnify(with event:NSEvent) {
        input?.session.adjustZoom(log2(max(0.1,1+event.magnification)))
    }
    override func scrollWheel(with event:NSEvent) {
        guard let input, bounds.width>1 else { return }
        let dx = event.scrollingDeltaX, dy = event.scrollingDeltaY
        if scrollIsZoom != true, !event.phase.isDisjoint(with:[.ended,.cancelled]) { input.session.drop() }
        guard dx != 0 || dy != 0 else { return }
        let wheel = !event.hasPreciseScrollingDeltas
        if wheel || event.phase.contains(.began) || scrollIsZoom == nil ||
            (event.phase.isEmpty && event.momentumPhase.isEmpty) {
            scrollIsZoom = abs(dy)>abs(dx) && !event.modifierFlags.contains(.shift)
        }
        if scrollIsZoom == true {
            guard event.momentumPhase.isEmpty else { return }
            input.session.adjustZoom(wheel ? max(-1,min(1,dy)) : dy/180)
        } else {
            let amount = (abs(dx)>=abs(dy) ? dx:dy)*(wheel ? 15:1)
            let fine = event.modifierFlags.contains(.shift) ? 0.2:1.0
            guard event.momentumPhase.isEmpty || !input.session.playing else { return }
            input.session.drag(by:-amount*fine*input.session.span/bounds.width,lasting:0.4)
        }
    }
}

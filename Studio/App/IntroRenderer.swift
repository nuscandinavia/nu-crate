import AppKit
import CoreText
import Metal

struct IntroAsk {
    var id: UInt64 = 0, text: UnsafePointer<UInt8>? = nil, count: UInt64 = 0, size = 0.0, track = 0.0, weight: UInt32 = 0, kind: UInt32 = 0
}
struct IntroGlyph {
    var id: UInt64 = 0, cut: (Float, Float, Float, Float) = (0, 0, 0, 0), size: (Float, Float) = (0, 0), left: Float = 0, base: Float = 0, advance: Float = 0, spare: Float = 0
}
struct IntroState {
    var beat = 0.0, end = 0.0, leave = 0.0, unit = 1.0, veil = 1.0, list = 0.0, split = 0.0, caption = 0.0, curtain = 0.0, stems = 0.0, assist = 0.0
    var step: UInt32 = 0, flags: UInt32 = 0
    var rows = (x: 0.0, y: 0.0, z: 0.0, w: 0.0), line = (x: 0.0, y: 0.0, z: 0.0, w: 0.0)
    var still: Bool { flags & 1 != 0 }
    var tried: Bool { flags & 2 != 0 }
    var leaving: Bool { flags & 4 != 0 }
    var over: Bool { flags & 8 != 0 }
    var playable: Bool { flags & 16 != 0 }
    var heard: Bool { flags & 32 != 0 }
    var resting: Bool { flags & 64 != 0 }
}

@_silgen_name("nu_intro_open") func introOpen() -> OpaquePointer?
@_silgen_name("nu_intro_close") func introClose(_ intro: OpaquePointer)
@_silgen_name("nu_intro_facts") func introFacts(_ intro: OpaquePointer, _ json: UnsafePointer<CChar>)
@_silgen_name("nu_intro_keys") func introKeys(_ intro: OpaquePointer, _ json: UnsafePointer<CChar>)
@_silgen_name("nu_intro_wave") func introWave(_ intro: OpaquePointer, _ data: UnsafePointer<Float>?, _ count: UInt64)
@_silgen_name("nu_intro_tick") func introTick(_ intro: OpaquePointer, _ seconds: Double)
@_silgen_name("nu_intro_ready") func introReady(_ intro: OpaquePointer)
@_silgen_name("nu_intro_frame") func introFrame(_ intro: OpaquePointer, _ w: Double, _ h: Double, _ scale: Double, _ count: UnsafeMutablePointer<UInt64>) -> UnsafeRawPointer?
@_silgen_name("nu_intro_ask") func introAsk(_ intro: OpaquePointer, _ index: UInt64, _ ask: UnsafeMutablePointer<IntroAsk>) -> Bool
@_silgen_name("nu_intro_glyphs") func introGlyphs(_ intro: OpaquePointer, _ list: UnsafePointer<IntroGlyph>?, _ count: UInt64)
@_silgen_name("nu_intro_fresh") func introFresh(_ intro: OpaquePointer)
@_silgen_name("nu_intro_press") func introPress(_ intro: OpaquePointer, _ key: UInt64, _ shift: Bool, _ down: Bool)
@_silgen_name("nu_intro_shift") func introShift(_ intro: OpaquePointer, _ down: Bool)
@_silgen_name("nu_intro_move") @discardableResult func introMove(_ intro: OpaquePointer, _ what: UInt32, _ value: Double) -> Bool
@_silgen_name("nu_intro_state") func introState(_ intro: OpaquePointer, _ state: UnsafeMutablePointer<IntroState>)
@_silgen_name("nu_intro_step") func introStep(_ index: UInt64) -> Double
@_silgen_name("nu_intro_say") func introSay(_ intro: OpaquePointer, _ count: UnsafeMutablePointer<UInt64>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_intro_key") func introKey(_ intro: OpaquePointer, _ index: UInt64, _ area: UnsafeMutablePointer<Double>) -> Bool

private let introShader = """
#include <metal_stdlib>
using namespace metal;
struct Quad { float4 area, cut, fill, line, shape, wipe; };
struct Room { float2 size; float scale; float curtain; };
static float open(float x, constant Room &room) { return room.curtain > 0.0 ? smoothstep(room.curtain - room.size.x * 0.07, room.curtain, x) : 1.0; }
struct Point { float4 at [[position]]; float2 p; float2 uv; uint n [[flat]]; };
vertex Point introVertex(uint v [[vertex_id]], uint n [[instance_id]], constant Quad *quads [[buffer(0)]], constant Room &room [[buffer(1)]]) {
    constant Quad &q = quads[n];
    float2 corner = float2(v & 1, v >> 1);
    float grow = q.shape.z == 1.0 ? 0.0 : 1.0 / room.scale;
    float2 p = q.area.xy - grow + corner * (q.area.zw + 2.0 * grow);
    Point out;
    out.at = float4(p.x / room.size.x * 2.0 - 1.0, 1.0 - p.y / room.size.y * 2.0, 0.0, 1.0);
    out.p = p;
    float2 k = (p - q.area.xy) / max(q.area.zw, float2(0.0001));
    out.uv = mix(q.cut.xy, q.cut.zw, k);
    out.n = n;
    return out;
}
static float boxed(float2 p, float4 area, float scale) {
    float2 a = (p - area.xy) * scale, b = (area.xy + area.zw - p) * scale;
    float2 k = clamp(min(b, 0.5) + min(a, 0.5), 0.0, 1.0);
    return k.x * k.y;
}
static float rounded(float2 p, float4 area, float r) {
    float2 half_ = area.zw * 0.5, q = abs(p - area.xy - half_) - half_ + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
fragment float4 introFragment(Point in [[stage_in]], constant Quad *quads [[buffer(0)]], constant Room &room [[buffer(1)]],
                              texture2d<float> glyphs [[texture(0)]], texture2d_array<float> covers [[texture(1)]]) {
    constexpr sampler near(filter::nearest), smooth(filter::linear, mip_filter::linear, address::clamp_to_edge);
    constant Quad &q = quads[in.n];
    float kind = q.shape.z, alpha = 1.0, open_ = open(in.p.x, room);
    float4 color = q.fill;
    float soft = 1.0;
    if (q.wipe.x != 0.0 || q.wipe.y != 0.0) {
        float s = clamp((in.p.x - q.wipe.x) / (q.wipe.y - q.wipe.x), 0.0, 1.0);
        soft = 1.0 - s * s * (3.0 - 2.0 * s);
    }
    if (kind == 1.0) {
        alpha = q.shape.w > 0.0 ? glyphs.sample(smooth, in.uv, level(0.0)).r : glyphs.sample(near, in.uv, level(0.0)).r;
        color.a *= alpha * soft;
        return float4(color.rgb * color.a, color.a) * open_;
    }
    if (kind == 3.0) {
        float2 k = (in.p - q.area.xy);
        if (q.shape.w > 0.0) k.y = q.area.w - k.y;
        float w = q.area.z, h = q.area.w, len = length(float2(w * 0.5, h));
        float left = (k.x * h - k.y * w * 0.5) / len, right = ((w - k.x) * h - k.y * w * 0.5) / len;
        float d = min(min(left, right), k.y);
        color.a *= clamp(d * room.scale + 0.5, 0.0, 1.0);
        return float4(color.rgb * color.a, color.a) * open_;
    }
    if (kind == 4.0) {
        float k = (in.p.x - q.area.x) / max(q.area.z, 0.0001);
        float2 slope = (q.cut.zw - q.cut.xy) / max(q.area.z, 0.0001);
        float2 away = float2(in.p.y - mix(q.cut.x, q.cut.z, k), mix(q.cut.y, q.cut.w, k) - in.p.y) * room.scale / sqrt(1.0 + slope * slope);
        color.a *= boxed(in.p, q.area, room.scale) * clamp(min(away.x, 0.5) + min(away.y, 0.5), 0.0, 1.0);
        return float4(color.rgb * color.a, color.a) * open_;
    }
    if (kind == 5.0) {
        float2 side = float2(q.area.z * 0.5, q.area.w), c = float2(abs(in.p.x - q.area.x - side.x), in.p.y - q.area.y);
        float outer = q.shape.x;
        float2 o = c - side + outer;
        float shell = o.x > 0.0 && o.y > 0.0 ? length(o) - outer : max(c.x - side.x, c.y - side.y);
        float2 slot = float2(side.x - q.cut.x, q.cut.y), bend = q.cut.zw, i = c - slot + bend;
        float inner = max(c.x - slot.x, c.y - slot.y);
        if (bend.x > 0.0 && i.x > 0.0 && i.y > 0.0) {
            float f = length(i / bend), g = length(i / (bend * bend));
            inner = f * (f - 1.0) / max(g, 0.0001);
        }
        float2 cover = clamp(float2(min(-shell, c.y), inner) * room.scale + 0.5, 0.0, 1.0);
        color.a *= cover.x * cover.y;
        return float4(color.rgb * color.a, color.a) * open_;
    }
    float r = min(q.shape.x, min(q.area.z, q.area.w) * 0.5);
    float d = rounded(in.p, q.area, r);
    alpha = r > 0.0 ? clamp(0.5 - d * room.scale, 0.0, 1.0) : boxed(in.p, q.area, room.scale);
    if (kind == 2.0) {
        float3 art = covers.sample(smooth, clamp(in.uv, 0.0, 1.0), uint(q.shape.w)).rgb;
        float light = dot(art, float3(0.2126, 0.7152, 0.0722));
        art = mix(art, float3(0.62), q.wipe.w);
        art = mix(art, float3(0.25 + 0.75 * light), q.wipe.z);
        color.rgb = art;
        soft = 1.0;
    }
    if (q.shape.y > 0.0 && q.line.a > 0.0) {
        float line = clamp(d * room.scale + q.shape.y * room.scale + 0.5, 0.0, 1.0);
        if (kind == 0.0 && q.wipe.z > 0.0) {
            float2 c = abs(in.p - q.area.xy - q.area.zw * 0.5) - q.area.zw * 0.5;
            float2 from = in.p - q.area.xy - q.area.zw * 0.5;
            float along = c.x > c.y ? from.y : from.x;
            float wave = abs(fract(along / q.wipe.z + 0.25) - 0.5) * q.wipe.z;
            line *= clamp((wave - q.wipe.z * 0.25) * room.scale + 0.5, 0.0, 1.0);
        }
        float over = q.line.a * line;
        float a = over + color.a * (1.0 - over);
        color.rgb = a > 0.0 ? (q.line.rgb * over + color.rgb * color.a * (1.0 - over)) / a : float3(0.0);
        color.a = a;
    }
    color.a *= alpha * (kind == 0.0 && q.wipe.z == 0.0 ? soft : 1.0);
    return float4(color.rgb * color.a, color.a) * open_;
}
"""

final class IntroRenderer {
    static let quad = 96, side = 512, layers = 24
    static let atlas = (width: 4096, height: 2048)
    let atlas: (width: Int, height: Int)
    let device: MTLDevice
    let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private let brand: (CGFloat) -> NSFont
    private var glyphs: MTLTexture
    private var art: MTLTexture
    private var pen = (x: 1, y: 1, tall: 0)
    private var view = SIMD3<Double>()
    private var buffers = [MTLBuffer]()
    private var turn = 0
    private let gate = DispatchSemaphore(value: 3)
    private(set) var full = false, restarts = 0

    init?(device: MTLDevice? = MTLCreateSystemDefaultDevice(), atlas: (width: Int, height: Int) = IntroRenderer.atlas, brand: @escaping (CGFloat) -> NSFont) {
        guard let device, let queue = device.makeCommandQueue(), let library = try? device.makeLibrary(source: introShader, options: nil) else { return nil }
        (self.device, self.queue, self.atlas, self.brand) = (device, queue, atlas, brand)
        let plan = MTLRenderPipelineDescriptor()
        plan.vertexFunction = library.makeFunction(name: "introVertex")
        plan.fragmentFunction = library.makeFunction(name: "introFragment")
        let out = plan.colorAttachments[0]!
        out.pixelFormat = .bgra8Unorm
        out.isBlendingEnabled = true
        (out.sourceRGBBlendFactor, out.sourceAlphaBlendFactor) = (.one, .one)
        (out.destinationRGBBlendFactor, out.destinationAlphaBlendFactor) = (.oneMinusSourceAlpha, .oneMinusSourceAlpha)
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: plan),
              let glyphs = Self.texture(device, .r8Unorm, atlas.width, atlas.height),
              let art = Self.texture(device, .bgra8Unorm, 1, 1, layers: 1) else { return nil }
        (self.pipeline, self.glyphs, self.art) = (pipeline, glyphs, art)
        for _ in 0..<3 { buffers.append(device.makeBuffer(length: Self.quad * 4096, options: .storageModeShared)!) }
    }

    private static func texture(_ device: MTLDevice, _ format: MTLPixelFormat, _ width: Int, _ height: Int, layers: Int = 0) -> MTLTexture? {
        let plan = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: width, height: height, mipmapped: layers > 1)
        if layers > 0 { plan.textureType = .type2DArray; plan.arrayLength = layers }
        plan.usage = .shaderRead
        plan.storageMode = .shared
        return device.makeTexture(descriptor: plan)
    }

    struct Level { let size: Int, bytes: Data }

    static func levels(_ image: CGImage) -> [Level] {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!, info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        var from = image, size = side, out = [Level]()
        while size >= 1 {
            guard let context = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: size * 4, space: space, bitmapInfo: info), let data = context.data else { return [] }
            context.interpolationQuality = .high
            let (w, h) = (CGFloat(from.width), CGFloat(from.height)), fit = CGFloat(size) / min(w, h)
            context.draw(from, in: CGRect(x: (CGFloat(size) - w * fit) / 2, y: (CGFloat(size) - h * fit) / 2, width: w * fit, height: h * fit))
            out.append(Level(size: size, bytes: Data(bytes: data, count: size * size * 4)))
            guard let next = context.makeImage() else { return [] }
            (from, size) = (next, size / 2)
        }
        return out
    }

    func cover(_ levels: [Level], at layer: Int) {
        guard layer < Self.layers, levels.first?.size == Self.side else { return }
        if art.width != Self.side, let next = Self.texture(device, .bgra8Unorm, Self.side, Self.side, layers: Self.layers) { art = next }
        for (n, level) in levels.enumerated() where n < art.mipmapLevelCount {
            level.bytes.withUnsafeBytes { art.replace(region: MTLRegionMake2D(0, 0, level.size, level.size), mipmapLevel: n, slice: layer, withBytes: $0.baseAddress!, bytesPerRow: level.size * 4, bytesPerImage: 0) }
        }
    }

    func dropCovers() {
        if art.width > 1, let one = Self.texture(device, .bgra8Unorm, 1, 1, layers: 1) { art = one }
    }

    private static func icon(_ act: String, _ size: CGFloat) -> (bytes: [UInt8], wide: Int, tall: Int)? {
        guard let image = KeyIcon.make(act, size) else { return nil }
        let wide = Int(ceil(image.size.width)) + 4, tall = Int(ceil(image.size.height)) + 4
        guard let context = CGContext(data: nil, width: wide, height: tall, bitsPerComponent: 8, bytesPerRow: wide * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let pixels = context.data?.assumingMemoryBound(to: UInt8.self) else { return nil }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        image.draw(in: CGRect(x: 2, y: 2, width: image.size.width, height: image.size.height))
        NSGraphicsContext.restoreGraphicsState()
        func inked(_ x: Int, _ y: Int) -> Bool { pixels[(y * wide + x) * 4 + 3] > 0 }
        let columns = (0..<wide).filter { x in (0..<tall).contains { inked(x, $0) } }, lines = (0..<tall).filter { y in (0..<wide).contains { inked($0, y) } }
        guard let left = columns.first, let right = columns.last, let top = lines.first, let foot = lines.last else { return nil }
        let bytes = (top...foot).flatMap { y in (left...right).map { pixels[(y * wide + $0) * 4 + 3] } }
        return (bytes, right - left + 1, foot - top + 1)
    }
    private func place(_ wide: Int, _ tall: Int, _ bytes: UnsafeRawPointer) -> (Float, Float, Float, Float)? {
        if pen.x + wide + 1 > atlas.width { pen = (1, pen.y + pen.tall + 1, 0) }
        if pen.y + tall + 1 > atlas.height { full = true; return nil }
        glyphs.replace(region: MTLRegionMake2D(pen.x, pen.y, wide, tall), mipmapLevel: 0, withBytes: bytes, bytesPerRow: wide)
        let (w, h, x, y) = (Float(atlas.width), Float(atlas.height), pen.x, pen.y)
        pen = (x + wide + 1, y, max(pen.tall, tall))
        return (Float(x) / w, Float(y) / h, Float(x + wide) / w, Float(y + tall) / h)
    }
    private func write(_ intro: OpaquePointer, scale: CGFloat) -> Bool {
        var ask = IntroAsk(), found = [IntroGlyph](), index: UInt64 = 0
        while introAsk(intro, index, &ask) {
            index += 1
            guard let text = ask.text else { continue }
            let words = String(decoding: UnsafeBufferPointer(start: text, count: Int(ask.count)), as: UTF8.self)
            let size = CGFloat(ask.size) * scale
            if ask.kind & 2 != 0 {
                var glyph = IntroGlyph(id: ask.id)
                if let ink = Self.icon(words, size) {
                    guard let cut = place(ink.wide, ink.tall, ink.bytes) else { return false }
                    glyph.cut = cut
                    glyph.size = (Float(CGFloat(ink.wide) / scale), Float(CGFloat(ink.tall) / scale))
                }
                found.append(glyph)
                continue
            }
            let weight: NSFont.Weight = ask.weight >= 700 ? .bold : ask.weight >= 600 ? .semibold : ask.weight >= 500 ? .medium : .regular
            let native = ask.kind & 4 != 0, zoom = native ? scale : 1
            let font = ask.kind & 1 != 0 ? brand(size / zoom) : NSFont.systemFont(ofSize: size / zoom, weight: weight)
            var style: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.white]
            if ask.track != 0 { style[.kern] = CGFloat(ask.track) * scale }
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: words, attributes: style))
            let advance = CTLineGetTypographicBounds(line, nil, nil, nil) * Double(zoom)
            let bounds = CTLineGetBoundsWithOptions(line, .useGlyphPathBounds).applying(CGAffineTransform(scaleX: zoom, y: zoom))
            var glyph = IntroGlyph(id: ask.id)
            glyph.advance = Float(advance / Double(scale))
            if bounds.width > 0, bounds.height > 0 {
                let left = Int(floor(bounds.minX)) - 1, foot = Int(floor(bounds.minY)) - 1
                let wide = min(Int(ceil(bounds.maxX)) + 1 - left, atlas.width - 2), tall = min(Int(ceil(bounds.maxY)) + 1 - foot, atlas.height - 2)
                guard let context = CGContext(data: nil, width: wide, height: tall, bitsPerComponent: 8, bytesPerRow: wide, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return false }
                context.setShouldSmoothFonts(native)
                context.scaleBy(x: zoom, y: zoom)
                context.textPosition = CGPoint(x: CGFloat(-left) / zoom, y: CGFloat(-foot) / zoom)
                CTLineDraw(line, context)
                guard let cut = place(wide, tall, context.data!) else { return false }
                glyph.cut = cut
                glyph.size = (Float(CGFloat(wide) / scale), Float(CGFloat(tall) / scale))
                glyph.left = Float(CGFloat(left) / scale)
                glyph.base = Float(CGFloat(tall + foot) / scale)
            }
            found.append(glyph)
        }
        introGlyphs(intro, found, UInt64(found.count))
        return !found.isEmpty
    }

    private func empty(_ intro: OpaquePointer) {
        introFresh(intro)
        pen = (1, 1, 0)
        full = false
        restarts += 1
        if let next = Self.texture(device, .r8Unorm, atlas.width, atlas.height) { glyphs = next }
    }

    private func quads(_ intro: OpaquePointer, _ size: CGSize, _ scale: CGFloat) -> UnsafeRawBufferPointer? {
        let now = SIMD3(Double(size.width), Double(size.height), Double(scale))
        if now != view { view = now; empty(intro) }
        var count: UInt64 = 0
        for _ in 0..<6 {
            guard let found = introFrame(intro, size.width, size.height, scale, &count) else { return nil }
            if write(intro, scale: scale) { continue }
            guard full else { return UnsafeRawBufferPointer(start: found, count: Int(count) * Self.quad) }
            empty(intro)
        }
        guard let found = introFrame(intro, size.width, size.height, scale, &count) else { return nil }
        return UnsafeRawBufferPointer(start: found, count: Int(count) * Self.quad)
    }

    func draw(_ intro: OpaquePointer, into target: MTLTexture, size: CGSize, scale: CGFloat, commands: MTLCommandBuffer, curtain: Double = 0) {
        guard let list = quads(intro, size, scale) else { return }
        gate.wait()
        commands.addCompletedHandler { [gate] _ in gate.signal() }
        turn = (turn + 1) % buffers.count
        if buffers[turn].length < list.count, let more = device.makeBuffer(length: list.count * 2, options: .storageModeShared) { buffers[turn] = more }
        if let from = list.baseAddress, list.count > 0 { buffers[turn].contents().copyMemory(from: from, byteCount: list.count) }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .store
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: curtain > 0 ? 0 : 1)
        guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
        var room = SIMD4<Float>(Float(size.width), Float(size.height), Float(scale), Float(curtain))
        encoder.setRenderPipelineState(pipeline)
        encoder.setVertexBuffer(buffers[turn], offset: 0, index: 0)
        encoder.setVertexBytes(&room, length: 16, index: 1)
        encoder.setFragmentBuffer(buffers[turn], offset: 0, index: 0)
        encoder.setFragmentBytes(&room, length: 16, index: 1)
        encoder.setFragmentTexture(glyphs, index: 0)
        encoder.setFragmentTexture(art, index: 1)
        if list.count > 0 { encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: list.count / Self.quad) }
        encoder.endEncoding()
    }

    func picture(_ intro: OpaquePointer, size: CGSize, scale: CGFloat, curtain: Double = 0) -> CGImage? {
        let (w, h) = (Int(size.width * scale), Int(size.height * scale))
        guard let target = canvas(w, h), let commands = queue.makeCommandBuffer() else { return nil }
        draw(intro, into: target, size: size, scale: scale, commands: commands, curtain: curtain)
        commands.commit()
        commands.waitUntilCompleted()
        var bytes = Data(count: w * h * 4)
        bytes.withUnsafeMutableBytes { target.getBytes($0.baseAddress!, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0) }
        guard let from = CGDataProvider(data: bytes as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue), provider: from, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    func canvas(_ width: Int, _ height: Int) -> MTLTexture? {
        let plan = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false)
        plan.usage = [.renderTarget, .shaderRead]
        plan.storageMode = .shared
        return device.makeTexture(descriptor: plan)
    }
}

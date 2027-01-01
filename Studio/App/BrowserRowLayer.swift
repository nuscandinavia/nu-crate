import AppKit
import CoreText
import StudioKit

struct BrowserFace {
    let font: CTFont
    let attributes: CFDictionary
    let ascent, height: CGFloat

    init(_ size: CGFloat, _ weight: NSFont.Weight, _ color: CGColor) {
        font = NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight) as CTFont
        attributes = [kCTFontAttributeName: font, kCTForegroundColorAttributeName: color] as CFDictionary
        ascent = CTFontGetAscent(font)
        height = CTFontGetAscent(font) + CTFontGetDescent(font) + CTFontGetLeading(font)
    }

    func width(_ text: String) -> CGFloat {
        line(text, .greatestFiniteMagnitude).map { CGFloat(CTLineGetTypographicBounds($0, nil, nil, nil)).rounded(.up) } ?? 0
    }

    func line(_ text: String, _ width: CGFloat, _ cut: CTLineTruncationType = .end) -> CTLine? {
        guard !text.isEmpty else { return nil }
        var value = text
        if let split = text.firstIndex(where: \.isNewline) { value = String(text[..<split]) + "…" }
        let line = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, value as CFString, attributes))
        guard CTLineGetTypographicBounds(line, nil, nil, nil) > width else { return line }
        let mark = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, "…" as CFString, attributes))
        return CTLineCreateTruncatedLine(line, width, cut, mark)
    }
}

enum BrowserInk {
    static func gray(_ white: CGFloat, _ alpha: CGFloat = 1) -> CGColor { CGColor(srgbRed: white, green: white, blue: white, alpha: alpha) }
    static let ink = gray(0.96), secondary = gray(0.75), tertiary = gray(0.59), fill = gray(0.96, 0.068)
    static let edge = gray(0.5), picked = gray(0.13), paper = gray(0), dim = gray(0.26), black = gray(0), white = gray(1)

    static let position = BrowserFace(12, .regular, tertiary), badge = BrowserFace(11, .bold, black)
    static let title = BrowserFace(13.5, .medium, ink), artist = BrowserFace(13.5, .regular, secondary)
    static let genre = BrowserFace(12, .medium, ink), bpm = BrowserFace(13.5, .regular, ink)
    static let release = BrowserFace(12, .regular, secondary), location = BrowserFace(12, .regular, tertiary)
    static let hours = BrowserFace(10.5, .regular, secondary)
    static let letters = BrowserFace(12, .medium, secondary)
    static let match = BrowserFace(13.5, .medium, black), near = BrowserFace(13.5, .regular, ink)
    private static func rgb(_ value: Int) -> CGColor {
        let part = { (shift: Int) in CGFloat(value >> shift & 255) / 255 }
        return CGColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: 1)
    }
    static let palette: [CGColor] = [gray(0, 0), rgb(0xf870f8), rgb(0xf80000), rgb(0xf8a030), rgb(0xf8e330),
                                     rgb(0x00e000), rgb(0x00c0f8), rgb(0x0050f8), rgb(0x9808f8)]

    private static var symbols = [String: (CGImage, NSSize)]()

    static func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ color: CGColor, _ scale: CGFloat) -> (CGImage, NSSize)? {
        let key = "\(name) \(size) \(weight.rawValue) \(color.components ?? []) \(scale)"
        if let cached = symbols[key] { return cached }
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: size, weight: weight)) else { return nil }
        let area = image.size
        let w = Int((area.width * scale).rounded(.up)), h = Int((area.height * scale).rounded(.up))
        guard w > 0, h > 0, let g = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        g.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: g, flipped: false)
        image.draw(in: NSRect(origin: .zero, size: area))
        NSGraphicsContext.restoreGraphicsState()
        g.setBlendMode(.sourceIn)
        g.setFillColor(color)
        g.fill(CGRect(origin: .zero, size: area))
        guard let result = g.makeImage() else { return nil }
        symbols[key] = (result, area)
        return (result, area)
    }

    static func note(_ scale: CGFloat) -> CGImage? {
        let key = "note \(scale)"
        if let cached = strips[key] { return cached }
        let side = 30 * scale
        guard let (image, _) = symbol("music.note", 13.5, .regular, tertiary, scale),
              let g = CGContext(data: nil, width: Int(side), height: Int(side), bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let w = CGFloat(image.width), h = CGFloat(image.height)
        g.draw(image, in: CGRect(x: ((side - w + scale) / 2).rounded(), y: ((side - h) / 2).rounded(.down), width: w, height: h))
        strips[key] = g.makeImage()
        return strips[key]
    }

    private static var strips = [String: CGImage]()

    static func stars(_ lit: Int, _ scale: CGFloat) -> CGImage? {
        let key = "\(lit) \(scale)"
        if let cached = strips[key] { return cached }
        guard let g = CGContext(data: nil, width: Int(85 * scale), height: Int(31 * scale), bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        g.scaleBy(x: scale, y: scale)
        for star in 1...5 {
            guard let (image, size) = symbol("star.fill", 11.5, .medium, star <= lit ? ink : dim, scale) else { return nil }
            let x = CGFloat(star - 1) * 17 + (17 - size.width) / 2, y = (31 - size.height) / 2
            g.draw(image, in: CGRect(x: (x * scale).rounded() / scale, y: (y * scale).rounded() / scale,
                                     width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale))
        }
        let result = g.makeImage()
        strips[key] = result
        return result
    }
}

final class BrowserRowLayer: CALayer {
    struct Content: Equatable {
        let song: Song
        let entry: BrowserEntry
        let spans: BrowserSpans
        let loaded: Int?
        let played, tagged: Bool
        var doubted = false
        let camelot: Bool
        let relation: Int
        let editing, shared: BrowserField?
        let facts: TrackFacts?
        var previewing = false
        var colored = false
        private static let home = NSHomeDirectory() + "/"

        var matchDescription: String { relation == 1 ? "Matches master key" : "Compatible with master key" }
        var positionText: String { loaded.map { "\($0)" } ?? String.localizedStringWithFormat("%lld", entry.position + 1) }

        func text(_ column: BrowserColumn) -> String {
            if let field = column.field { return field.text(song, camelot: camelot) }
            switch column {
            case .album: return song.album
            case .label: return song.label ?? ""
            case .color: return song.color > 0 && TrackPalette.names.indices.contains(song.color) ? TrackPalette.names[song.color] : ""
            case .year: return song.shownYear.map(String.init) ?? ""
            case .composer: return song.composer ?? ""
            case .trackNumber: return song.track.map(String.init) ?? ""
            case .disc: return song.disc.map(String.init) ?? ""
            case .time where song.id.hasPrefix(PlayedSet.line): return ""
            case .time: return song.clock
            case .fileType: return song.fileType
            case .fileName: return song.fileName
            case .location: return song.path.hasPrefix(Self.home) ? "~" + song.path.dropFirst(Self.home.count - 1) : song.path
            case .hotCues: return song.hot.keys.sorted().joined(separator: " ")
            default: return facts?.text(column) ?? ""
            }
        }
    }

    enum Tint { case none, hovered, picked, primary }

    static let slots = ["A", "B", "C", "D", "E", "F", "G", "H"]
    static let pitch: CGFloat = 13
    private(set) var content: Content?
    private(set) var cover: CGImage?
    private let strip = CALayer(), art = CALayer(), stars = CALayer(), check = CALayer(), rule = CALayer(), bar = CALayer(), head = CALayer()
    private var parts: [CALayer] { [strip, art, stars, check, rule, bar, head] }
    private var part = 0.0
    private var artKey: [String]?
    private var stripKey: StripRequest?
    private var artTask: Task<Void, Never>?
    private var stripTask: Task<Void, Never>?

    override init() {
        super.init()
        isOpaque = false
        needsDisplayOnBoundsChange = true
        backgroundColor = BrowserInk.paper
        rule.backgroundColor = BrowserInk.fill
        bar.backgroundColor = BrowserInk.ink
        bar.isHidden = true
        head.backgroundColor = BrowserInk.white
        head.borderColor = BrowserInk.black
        head.borderWidth = 1
        head.isHidden = true
        art.backgroundColor = BrowserInk.fill
        art.masksToBounds = true
        art.contentsGravity = .center
        art.cornerCurve = .continuous
        for part in parts {
            part.delegate = Still.shared
            addSublayer(part)
        }
        delegate = Still.shared
    }

    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { nil }

    private final class Still: NSObject, CALayerDelegate {
        static let shared = Still()
        func action(for layer: CALayer, forKey event: String) -> CAAction? { NSNull() }
    }

    func scale(_ value: CGFloat) {
        guard contentsScale != value else { return }
        contentsScale = value
        for part in parts { part.contentsScale = value }
        light()
        placeholder()
        setNeedsDisplay()
    }

    func tint(_ tint: Tint) {
        let color = tint == .none ? BrowserInk.paper : tint == .hovered ? BrowserInk.fill : BrowserInk.picked
        if backgroundColor != color { backgroundColor = color }
        if bar.isHidden != (tint != .primary) { bar.isHidden = tint != .primary }
    }

    private func light() { stars.contents = BrowserInk.stars(content?.song.rating ?? 0, contentsScale) }

    private func placeholder() {
        guard cover == nil else { return }
        art.contentsGravity = .center
        art.contents = BrowserInk.note(contentsScale)
    }

    func show(_ next: Content) {
        guard content != next else { return }
        let old = content
        content = next
        if old?.spans != next.spans || old == nil { arrange(next.spans) }
        if old?.song.rating != next.song.rating { light() }
        let badged = next.played && next.spans.columns.contains(.art)
        if check.isHidden == badged || old == nil {
            check.isHidden = !badged
            if badged, check.contents == nil { check.contents = badge() }
        }
        if !art.isHidden { dress(next.song, next.spans.fill ? 112 : 72) }
        if !strip.isHidden { preview(next.song, strip.frame.width) }
        head.isHidden = !next.previewing || strip.isHidden
        setNeedsDisplay()
    }

    static let margin: CGFloat = 5
    func play(at part: Double) {
        self.part = part
        let x = strip.frame.minX + Self.margin + CGFloat(part) * (strip.frame.width - 2 * Self.margin)
        head.frame = CGRect(x: ((x - 2) * contentsScale).rounded() / contentsScale, y: strip.frame.minY, width: 4, height: strip.frame.height)
    }

    private func arrange(_ spans: BrowserSpans) {
        let h = bounds.height, tall = min(32, h - 4)
        func place(_ part: CALayer, _ column: BrowserColumn, _ area: (CGRect) -> CGRect) {
            let rect = spans.rect(column, height: h)
            part.isHidden = rect == nil
            if let rect { part.frame = area(rect) }
        }
        place(strip, .preview) { CGRect(x: $0.minX, y: (h - tall) / 2, width: $0.width, height: tall) }
        place(art, .art) { spans.fill ? CGRect(x: $0.minX, y: 0, width: $0.width, height: h - 1) : CGRect(x: $0.minX + 2.5, y: (h - 30) / 2, width: 30, height: 30) }
        place(stars, .rating) { CGRect(x: $0.minX, y: (h - 31) / 2, width: 85, height: 31) }
        art.cornerRadius = spans.fill ? 0 : 4
        let side: CGFloat = spans.fill ? 18 : 15, gap: CGFloat = spans.fill ? 3 : 1
        check.frame = CGRect(x: art.frame.maxX - side - gap, y: art.frame.maxY - side - gap, width: side, height: side)
        play(at: part)
        rule.frame = CGRect(x: 0, y: h - 1, width: bounds.width, height: 1)
        bar.frame = CGRect(x: 0, y: 0, width: 3, height: h - 1)
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        if let content { arrange(content.spans) }
    }

    private func badge() -> CGImage? {
        let side = 18 * contentsScale
        guard let g = CGContext(data: nil, width: Int(side), height: Int(side), bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        g.scaleBy(x: contentsScale, y: contentsScale)
        g.setFillColor(BrowserInk.black)
        g.fillEllipse(in: CGRect(x: 0, y: 0, width: 18, height: 18))
        g.setFillColor(BrowserInk.white)
        g.fillEllipse(in: CGRect(x: 1, y: 1, width: 16, height: 16))
        g.setStrokeColor(BrowserInk.black)
        g.setLineWidth(1.8)
        g.setLineCap(.round)
        g.setLineJoin(.round)
        g.addLines(between: [CGPoint(x: 5.5, y: 8.75), CGPoint(x: 8, y: 6.25), CGPoint(x: 12.5, y: 11.75)])
        g.strokePath()
        return g.makeImage()
    }

    func renew(_ paths: Set<String>) {
        guard let content, paths.contains(content.song.path), !art.isHidden else { return }
        dress(content.song, content.spans.fill ? 112 : 72)
    }

    private func dress(_ song: Song, _ width: Int) {
        let key = [song.path, song.artwork ?? "", song.artOverride ?? "", "\(width)", "\(TrackArt.version(song.path))"]
        guard key != artKey else { return }
        let same = artKey?.dropLast() == key.dropLast()
        artKey = key
        artTask?.cancel()
        artTask = nil
        if let ready = TrackArt.cached(song.path, song.artwork, width: width, override: song.artOverride) { wear(ready); return }
        if !same {
            cover = nil
            placeholder()
        }
        artTask = Task { @MainActor [weak self] in
            let image = await TrackArt.load(song.path, song.artwork, width: width, override: song.artOverride)
            guard !Task.isCancelled, let self, self.artKey == key else { return }
            if let image { self.wear(image) } else if same {
                self.cover = nil
                self.placeholder()
            }
        }
    }

    private static let worn: NSCache<CGImage, CGImage> = {
        let c = NSCache<CGImage, CGImage>()
        c.countLimit = 96
        return c
    }()

    private func wear(_ image: CGImage) {
        cover = image
        art.contentsGravity = .resizeAspectFill
        let shown = Self.worn.object(forKey: image) ?? image.copy()
        if let shown { Self.worn.setObject(shown, forKey: image) }
        art.contents = shown ?? image
    }

    private func preview(_ song: Song, _ width: CGFloat) {
        let key = StripRequest(song, width: width)
        guard key != stripKey else { return }
        let resized = stripKey?.path == key.path && stripKey?.stamp == key.stamp
        stripKey = key
        stripTask?.cancel()
        stripTask = nil
        if let ready = BrowserStrips.cached(key) { strip.contents = ready; return }
        if !resized { strip.contents = nil }
        stripTask = Task(priority: .utility) { @MainActor [weak self] in
            let image = await BrowserStrips.load(key, raw: song.rawCues)
            guard !Task.isCancelled, let self, self.stripKey == key, let image else { return }
            self.strip.contents = image
        }
    }

    static func face(_ column: BrowserColumn) -> BrowserFace {
        switch column {
        case .title: return BrowserInk.title
        case .genre: return BrowserInk.genre
        case .bpm: return BrowserInk.bpm
        case .release, .added, .created, .year, .fileType, .color, .size, .bitrate, .sampleRate, .bitDepth: return BrowserInk.release
        case .location, .fileName: return BrowserInk.location
        case .hotCues: return BrowserInk.letters
        default: return BrowserInk.artist
        }
    }

    static func ideal(_ column: BrowserColumn, _ content: Content) -> CGFloat {
        switch column {
        case .rating: return 85
        case .preview: return 208
        case .hotCues: return CGFloat(slots.count) * pitch
        default:
            let text = face(column).width(content.text(column))
            return text + (column == .genre || column == .color ? 12 : column == .key && content.relation != 0 ? 5 : 0)
        }
    }

    override func draw(in g: CGContext) {
        guard let content else { return }
        let h = bounds.height, scale = contentsScale, spans = content.spans, song = content.song
        g.saveGState()
        if contentsAreFlipped() {
            g.translateBy(x: 0, y: h)
            g.scaleBy(x: 1, y: -1)
        }
        g.textMatrix = .identity
        func snap(_ v: CGFloat) -> CGFloat { (v * scale).rounded() / scale }
        @discardableResult func text(_ value: String, _ face: BrowserFace, x: CGFloat, width: CGFloat, cut: CTLineTruncationType = .end, centered: Bool = false) -> CGFloat {
            guard let line = face.line(value, width, cut) else { return 0 }
            let used = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
            let top = snap((h - face.height) / 2)
            g.textPosition = CGPoint(x: centered ? snap(x + (width - used) / 2) : x, y: h - top - snap(face.ascent))
            CTLineDraw(line, g)
            return used
        }
        func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ color: CGColor, x: CGFloat) {
            guard let (image, area) = BrowserInk.symbol(name, size, weight, color, scale) else { return }
            g.draw(image, in: CGRect(x: snap(x), y: snap((h - area.height) / 2), width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale))
        }
        func frame(_ x: CGFloat, _ width: CGFloat, _ color: CGColor) {
            g.setStrokeColor(color)
            g.setLineWidth(1)
            g.addPath(CGPath(roundedRect: CGRect(x: x + 0.5, y: (h - 27) / 2 + 0.5, width: width - 1, height: 26), cornerWidth: 3.5, cornerHeight: 3.5, transform: nil))
            g.strokePath()
        }
        for (i, column) in spans.columns.enumerated() {
            let x = spans.x[i], width = spans.width[i], face = Self.face(column)
            switch column {
            case .preview, .art, .rating: continue
            case .position:
                if content.previewing {
                    symbol("stop.fill", 13, .regular, BrowserInk.white, x: x + (width - (BrowserInk.symbol("stop.fill", 13, .regular, BrowserInk.white, scale)?.1.width ?? 13)) / 2)
                    continue
                }
                if content.loaded != nil {
                    g.setFillColor(BrowserInk.white)
                    g.fillEllipse(in: CGRect(x: x + 8.5, y: (h - 19) / 2, width: 19, height: 19))
                }
                text(content.positionText, content.loaded == nil ? BrowserInk.position : BrowserInk.badge, x: x, width: width, centered: true)
                continue
            case .tag:
                if content.tagged { symbol("tag.fill", 11, .regular, BrowserInk.white, x: x) }
                continue
            case .hotCues:
                for (n, slot) in Self.slots.enumerated() where song.hot[slot] != nil && CGFloat(n + 1) * Self.pitch <= width + 1 {
                    text(slot, face, x: x + CGFloat(n) * Self.pitch, width: Self.pitch)
                }
                continue
            default: break
            }
            let editing = column.field != nil && column.field == content.editing
            if editing || column.field != nil && column.field == content.shared { frame(x - 5, width + 5, editing ? BrowserInk.secondary : BrowserInk.dim) }
            let dotted = column == .genre || column == .color
            if dotted, BrowserInk.palette.indices.contains(song.color), song.color > 0 {
                g.setFillColor(BrowserInk.palette[song.color])
                g.fillEllipse(in: CGRect(x: x, y: (h - 6) / 2, width: 6, height: 6))
            }
            if editing { continue }
            let value = content.text(column)
            let shown = value.isEmpty && column != .comments ? "–" : value
            if dotted {
                text(shown, face, x: x + 12, width: width - 12)
            } else if column == .key && content.relation != 0 {
                let same = content.relation == 1, ink = same ? BrowserInk.match : BrowserInk.near
                let chip = CGRect(x: snap(x - 6), y: snap((h - 21) / 2), width: snap(min(width, ink.width(shown)) + 12), height: 21)
                let line = same ? chip : chip.insetBy(dx: 0.5, dy: 0.5)
                g.addPath(CGPath(roundedRect: line, cornerWidth: line.height / 2, cornerHeight: line.height / 2, transform: nil))
                g.setFillColor(BrowserInk.white)
                g.setStrokeColor(BrowserInk.edge)
                g.setLineWidth(1)
                if same { g.fillPath() } else { g.strokePath() }
                text(shown, ink, x: x, width: width)
            } else if column == .time, song.duration >= 3600, width < 56 {
                text(shown, shown.count > 7 ? BrowserInk.hours : BrowserInk.release, x: x, width: width + 3)
            } else if column == .title, content.doubted {
                symbol("questionmark.circle", 11, .regular, BrowserInk.secondary, x: x + min(width - 14, text(shown, face, x: x, width: width - 20) + 6))
            } else {
                text(shown, face, x: x, width: width, cut: column == .location ? .start : column == .fileName ? .middle : .end)
            }
        }
        g.restoreGState()
    }
}

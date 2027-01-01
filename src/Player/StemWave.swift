import AppKit
import Combine
import SwiftUI

struct StemWave: NSViewRepresentable {
    let stems: StemDeck
    let part: StemPart
    let level: Double
    let heard, solo: Bool
    func makeNSView(context: Context) -> StemWaveView { StemWaveView(stems, part) }
    func updateNSView(_ view: StemWaveView, context: Context) { view.show(level, heard:heard, solo:solo) }
}

final class StemWaveView: NSView {
    private struct Key: Equatable { let book: ObjectIdentifier, beat, scale: Double, wide, tall: Int, solo: Bool }
    private struct Tile { let ghost, light: CALayer, whole: Bool, made: Double }
    static let beats = 8.0
    private static let rim = 2

    private let stems: StemDeck, part: StemPart
    private let ghosts = CALayer(), lights = CALayer(), fade = CAGradientLayer()
    private var tiles = [Int: Tile](), key: Key?
    private var links = Set<AnyCancellable>()
    private var level = 0.0, heard = false, solo = false, time = 0.0
    private(set) var made = 0

    init(_ stems: StemDeck, _ part: StemPart) {
        (self.stems, self.part) = (stems, part)
        super.init(frame:.zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.addSublayer(ghosts)
        layer?.addSublayer(lights)
        layer?.masksToBounds = true
        (fade.startPoint, fade.endPoint) = (CGPoint(x:0, y:0.5), CGPoint(x:1, y:0.5))
        fade.colors = [0.0, 1, 0.45, 0].map { CGColor(gray:0, alpha:$0) }
        layer?.mask = fade
        guard let clock = stems.clock else { return }
        clock.times.sink { [weak self, weak clock] in self?.move(to:$0 + (clock?.slip ?? 0)) }.store(in:&links)
        stems.grown.sink { [weak self] in self?.again() }.store(in:&links)
    }
    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); needsLayout = true }
    override func layout() {
        super.layout()
        still {
            fade.frame = bounds
            let edge = min(0.5, 3 / max(1, bounds.width))
            fade.locations = [0, edge, max(edge, 1 - 3 * edge), 1].map { NSNumber(value:$0) }
            lights.position.y = bounds.midY
        }
        move(to:time)
    }
    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current, !context.isDrawingToScreen else { return }
        layer?.render(in:context.cgContext)
    }

    func show(_ level: Double, heard: Bool, solo: Bool) {
        let first = key == nil
        (self.level, self.heard, self.solo) = (level, heard, solo)
        CATransaction.begin()
        CATransaction.setDisableActions(first)
        CATransaction.setAnimationDuration(0.12)
        lights.transform = CATransform3DMakeScale(1, max(0.02, level), 1)
        lights.opacity = heard ? 1 : 0
        CATransaction.commit()
        move(to:time)
    }

    private func still(_ body: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        body()
        CATransaction.commit()
    }
    private func again() {
        guard tiles.values.contains(where:{ !$0.whole }) else { return }
        move(to:time, fresh:true)
    }
    private func move(to time: Double, fresh: Bool = false) {
        self.time = time
        let wide = Int(bounds.width), tall = Int(bounds.height)
        guard wide > 11, tall > 5, time.isFinite, let book = stems.wave else { return }
        let next = Key(book:book, beat:stems.beat, scale:Double(window?.backingScaleFactor ?? 2), wide:wide, tall:tall, solo:solo)
        still {
            if next != key {
                tiles.values.forEach(drop)
                (tiles, key) = ([:], next)
            }
            let long = Self.beats * next.beat, place = time / long, first = Int(place.rounded(.down)), now = CACurrentMediaTime()
            for n in tiles.keys where !(first - 1...first + 2).contains(n) { drop(tiles.removeValue(forKey:n)!) }
            for n in first...first + (place - Double(first) > 0.6 ? 2 : 1) {
                if let tile = tiles[n] {
                    guard !tile.whole, fresh || now - tile.made > 1 else { continue }
                    drop(tile)
                }
                tiles[n] = draw(n, next, now)
            }
            let x = -place * Double(wide)
            ghosts.position.x = x
            lights.position.x = x
        }
    }
    #if STUDIO_PLAYER_TESTS
    var place: Double { ghosts.position.x }
    func probe(_ time: Double) { move(to:time) }
    #endif
    private func drop(_ tile: Tile) {
        tile.ghost.removeFromSuperlayer()
        tile.light.removeFromSuperlayer()
    }

    private func draw(_ n: Int, _ key: Key, _ now: Double) -> Tile {
        let rim = Self.rim, columns = key.wide + 2 * rim, step = Self.beats * key.beat / Double(key.wide), from = Double(n * key.wide - rim) * step
        let sound = stems.outline(part, from:from, step:step, columns:columns)
        let middle = Double(key.tall) / 2, path = CGMutablePath()
        let points = (0..<columns).map { CGPoint(x:Double($0) + 0.5, y:max(0.6, Double(sound?.values[$0] ?? 0) * (middle - 0.5))) }
        for side in [1.0, -1] {
            let line = (side > 0 ? points : points.reversed()).map { CGPoint(x:$0.x, y:middle + side * $0.y) }
            if side > 0 { path.move(to:CGPoint(x:0, y:line[0].y)) } else { path.addLine(to:CGPoint(x:Double(columns), y:line[0].y)) }
            for (a, b) in zip(line, line.dropFirst()) { path.addQuadCurve(to:CGPoint(x:(a.x + b.x) / 2, y:(a.y + b.y) / 2), control:a) }
            path.addLine(to:CGPoint(x:side > 0 ? Double(columns) : 0, y:line.last!.y))
        }
        path.closeSubpath()
        func layer(_ gray: Double, _ home: CALayer, _ y: Double) -> CALayer {
            let layer = CALayer()
            layer.contents = image(path, gray, columns, key)
            layer.contentsScale = key.scale
            layer.frame = CGRect(x:Double(n * key.wide - rim), y:y, width:Double(columns), height:Double(key.tall))
            home.addSublayer(layer)
            return layer
        }
        made += 1
        return Tile(ghost:layer(key.solo ? 0.73 : 0.31, ghosts, 0), light:layer(key.solo ? 0.07 : 0.91, lights, -middle), whole:sound?.whole ?? false, made:now)
    }
    private func image(_ path: CGPath, _ gray: Double, _ columns: Int, _ key: Key) -> CGImage? {
        guard let space = CGColorSpace(name:CGColorSpace.sRGB),
              let area = CGContext(data:nil, width:Int(Double(columns) * key.scale), height:Int(Double(key.tall) * key.scale), bitsPerComponent:8, bytesPerRow:0, space:space,
                                   bitmapInfo:CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
        area.scaleBy(x:key.scale, y:key.scale)
        area.setFillColor(CGColor(srgbRed:gray, green:gray, blue:gray, alpha:1))
        area.addPath(path)
        area.fillPath()
        return area.makeImage()
    }
}

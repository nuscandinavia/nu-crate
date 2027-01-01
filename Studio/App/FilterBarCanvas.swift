import AppKit
import StudioKit
import SwiftUI

struct FilterShape: Equatable {
    static let height: CGFloat = 44
    let halves, chart, rings, keys, stars, dots: CGRect
    let key, star, dot, gap: CGFloat
    let lines: Int

    private struct Level { let key, star, dot: CGFloat, lines: Int, gap, rings, halves, least: CGFloat }
    private static let levels = [Level(key: 17, star: 17, dot: 17, lines: 1, gap: 26, rings: 13, halves: 19, least: 200),
                                 Level(key: 14.5, star: 15, dot: 15, lines: 1, gap: 20, rings: 12, halves: 18, least: 140),
                                 Level(key: 13, star: 13.5, dot: 15, lines: 2, gap: 16, rings: 11, halves: 17, least: 105),
                                 Level(key: 13, star: 12.5, dot: 14, lines: 2, gap: 13, rings: 0, halves: 16, least: 60)]
    static let plus: CGFloat = 10, most: CGFloat = 420

    init(_ width: CGFloat, musical: Bool = false) {
        func column(_ l: Level) -> CGFloat { musical ? max(l.key, 14.5) : l.key }
        func fixed(_ l: Level) -> CGFloat { l.halves + l.rings + column(l) * 12 + l.star * 5 + Self.plus + l.dot * 8 / CGFloat(l.lines) + l.gap * 4 }
        let level = Self.levels.first { width - fixed($0) >= $0.least } ?? Self.levels.last!
        (key, star, dot, gap, lines) = (column(level), level.star, level.dot, level.gap, level.lines)
        let high = Self.height
        var x: CGFloat = 0
        func take(_ width: CGFloat, _ after: CGFloat = 0) -> CGRect {
            defer { x += width + after }
            return CGRect(x: x, y: 0, width: width, height: high)
        }
        halves = take(level.halves)
        chart = take(min(Self.most, max(40, width - fixed(level))).rounded(.down), level.gap)
        rings = take(level.rings)
        keys = take(key * 12, level.gap)
        stars = take(level.star * 5, Self.plus + level.gap)
        dots = take(level.dot * 8 / CGFloat(level.lines), level.gap)
    }
    var width: CGFloat { dots.maxX + gap }

    func gap(after part: QuickPart) -> CGRect? {
        let end: CGFloat
        switch part {
        case .bpm: end = chart.maxX
        case .key: end = keys.maxX
        case .rating: end = stars.maxX + Self.plus
        case .color: end = dots.maxX
        case .genre: return nil
        }
        return CGRect(x: end, y: 0, width: gap, height: Self.height)
    }
}

struct FilterCanvas: NSViewRepresentable {
    @ObservedObject var quick: QuickBar
    let camelot: Bool

    func makeNSView(context: Context) -> FilterCanvasView { FilterCanvasView(quick) }
    func updateNSView(_ view: FilterCanvasView, context: Context) {
        view.camelot = camelot
        view.needsDisplay = true
    }
}

final class FilterCanvasView: NSView {
    enum Spot: Equatable {
        case value(QuickPart, Int), clear(QuickPart), halves
        var part: QuickPart? { if case .value(let part, _) = self { part } else { nil } }
    }

    static let strip = [2, 3, 4, 5, 6, 7, 8, 1]
    var camelot = true { didSet { if camelot != oldValue { shape = FilterShape(bounds.width, musical: !camelot) } } }
    private let quick: QuickBar
    private(set) var shape = FilterShape(600)
    private var hover: Spot?, quiet: Spot?
    private var press: (spot: Spot, at: NSPoint, from: Int, moved: Bool)?
    private var labels = (width: CGFloat(0), songs: [UInt32](), texts: [(x: CGFloat, text: NSAttributedString)]())

    init(_ quick: QuickBar) {
        self.quick = quick
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        shape = FilterShape(size.width, musical: !camelot)
        needsDisplay = true
    }

    private func value(_ part: QuickPart, _ point: NSPoint) -> Int? {
        func step(_ area: CGRect, _ size: CGFloat, _ count: Int) -> Int { min(count - 1, max(0, Int(((point.x - area.minX) / size).rounded(.down)))) }
        switch part {
        case .bpm:
            let x = Float((point.x - shape.chart.minX) / shape.chart.width)
            return (quick.cells.first { x < $0.to } ?? quick.cells.last).map { Int($0.bpm) }
        case .key: return step(shape.keys, shape.key, 12) + (point.y < bounds.midY ? 1 : 13)
        case .rating: return step(shape.stars, shape.star, 5) + 1
        case .color:
            let across = 8 / shape.lines
            return Self.strip[step(shape.dots, shape.dot, across) + (shape.lines > 1 && point.y >= bounds.midY ? across : 0)]
        case .genre: return nil
        }
    }

    private func spot(_ point: NSPoint) -> Spot? {
        guard bounds.contains(point) else { return nil }
        if shape.halves.contains(point) { return .halves }
        for (part, area) in [(QuickPart.bpm, shape.chart), (.key, shape.keys), (.rating, shape.stars), (.color, shape.dots)] {
            if area.contains(point) { return value(part, point).map { .value(part, $0) } }
            if quick.now.has(part), shape.gap(after: part)?.contains(point) == true { return .clear(part) }
        }
        return nil
    }

    private func edge(_ point: NSPoint) -> Int? {
        let spec = quick.now.spec
        guard spec.low > 0, shape.chart.insetBy(dx: -4, dy: 0).contains(point), let area = area(Int(spec.low), Int(spec.high)), area.width > 9 else { return nil }
        return abs(point.x - area.minX) <= 3.5 ? Int(spec.high) : abs(point.x - area.maxX) <= 3.5 ? Int(spec.low) : nil
    }

    private func track(_ event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil), next = spot(point)
        (edge(point) != nil && press == nil ? NSCursor.resizeLeftRight : .arrow).set()
        if next != quiet { quiet = nil }
        guard next != hover else { return }
        hover = next
        glance(event.modifierFlags)
        needsDisplay = true
    }

    private var shown: (part: QuickPart, filter: QuickFilter)? {
        guard press?.moved != true, let hover, hover != quiet, case .value(let part, let value) = hover else { return nil }
        return (part, quick.result(part, value))
    }

    private func glance(_ keys: NSEvent.ModifierFlags = []) {
        if let shown { quick.look(shown.filter, shown.part) } else { quick.look(nil) }
    }

    override func mouseEntered(with event: NSEvent) { track(event) }
    override func mouseMoved(with event: NSEvent) { track(event) }
    override func cursorUpdate(with event: NSEvent) { track(event) }
    override func mouseExited(with event: NSEvent) {
        NSCursor.arrow.set()
        settle()
    }
    func settle() {
        (hover, quiet) = (nil, nil)
        quick.look(nil)
        needsDisplay = true
    }
    override func viewWillMove(toWindow next: NSWindow?) {
        super.viewWillMove(toWindow: next)
        if next == nil { settle() }
    }

    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.control) { super.mouseDown(with: event); return }
        let point = convert(event.locationInWindow, from: nil)
        guard let spot = spot(point) else { return }
        var from = 0
        if case .value(let part, let value) = spot { from = part == .bpm ? edge(point) ?? value : value }
        press = (spot, point, from, false)
    }

    override func mouseDragged(with event: NSEvent) {
        guard var now = press, let part = now.spot.part else { return }
        let point = convert(event.locationInWindow, from: nil)
        if !now.moved {
            guard abs(point.x - now.at.x) >= 3 || abs(point.y - now.at.y) >= 6 && part == .key else { return }
            now.moved = true
            press = now
            quick.begin()
        }
        guard quick.held != nil, let to = value(part, point) else { return }
        quick.drag(part, now.from, to)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        guard let done = press else { return }
        press = nil
        if done.moved { quick.finish() } else if spot(convert(event.locationInWindow, from: nil)) == done.spot {
            switch done.spot {
            case .value(let part, let value): quick.press(part, value, add: event.modifierFlags.contains(.command))
            case .clear(let part): quick.clear(part)
            case .halves: quick.flipHalves()
            }
        }
        hover = spot(convert(event.locationInWindow, from: nil))
        quiet = hover
        quick.look(nil)
        needsDisplay = true
    }

    private func area(_ low: Int, _ high: Int) -> CGRect? {
        let inside = quick.cells.filter { (low...high).contains(Int($0.bpm)) }
        guard let first = inside.first, let last = inside.last else { return nil }
        let chart = shape.chart
        return CGRect(x: chart.minX + CGFloat(first.from) * chart.width, y: 0, width: CGFloat(last.to - first.from) * chart.width, height: bounds.height)
    }

    private func takes(_ spec: QuickSpec, _ bpm: Int) -> Bool {
        let near = { (bpm: Int) in (Int(spec.low)...Int(spec.high)).contains(bpm) }
        return spec.low > 0 && (near(bpm) || quick.halves && (near(bpm * 2) || near((bpm * 50 + 50) / 100)))
    }

    private static func has(_ mask: UInt32, _ bit: Int) -> Bool { mask >> UInt32(bit) & 1 == 1 }

    private func tone(_ part: QuickPart, chosen: Bool, next: Bool?) -> CGFloat {
        if let next { return next ? 0.82 : chosen ? 0.5 : quick.now.has(part) ? 0.24 : 0.38 }
        return chosen ? 0.96 : quick.now.has(part) ? 0.24 : 0.45
    }

    private func text(_ words: String, _ size: CGFloat, _ weight: NSFont.Weight, _ white: CGFloat) -> NSAttributedString {
        NSAttributedString(string: words, attributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight), .foregroundColor: NSColor(white: white, alpha: 1)])
    }
    private func fill(_ rect: CGRect, _ white: CGFloat) {
        NSColor(white: white, alpha: 1).setFill()
        rect.fill()
    }
    private func snap(_ x: CGFloat) -> CGFloat {
        let scale = window?.backingScaleFactor ?? 2
        return (x * scale).rounded() / scale
    }
    private func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ white: CGFloat, _ center: CGPoint) {
        guard let (image, area) = BrowserInk.symbol(name, size, weight, BrowserInk.gray(white), window?.backingScaleFactor ?? 2), let g = NSGraphicsContext.current?.cgContext else { return }
        g.saveGState()
        g.translateBy(x: snap(center.x - area.width / 2), y: snap(center.y - area.height / 2) + area.height)
        g.scaleBy(x: 1, y: -1)
        g.draw(image, in: CGRect(origin: .zero, size: area))
        g.restoreGState()
    }

    override func draw(_ dirty: NSRect) {
        let now = quick.now, shown = shown
        drawTempo(now.spec, shown?.part == .bpm ? shown?.filter.spec : nil)
        drawKeys(now.spec, shown?.part == .key ? shown?.filter.spec : nil)
        drawStars(now.spec, shown?.part == .rating ? shown?.filter.spec : nil)
        drawDots(now.spec, shown?.part == .color ? shown?.filter.spec : nil)
        for part in now.parts {
            guard let gap = shape.gap(after: part) else { continue }
            symbol("xmark", 8.5, .semibold, hover == .clear(part) ? 0.96 : 0.59, CGPoint(x: gap.midX, y: gap.midY))
        }
    }

    private func drawTempo(_ spec: QuickSpec, _ next: QuickSpec?) {
        let chart = shape.chart, base: CGFloat = 38, tall: CGFloat = 21
        let on = quick.halves, lit = hover == .halves
        for (words, y) in [("½", 16.5), ("2×", 28.0)] as [(String, CGFloat)] {
            let text = text(words, 10, .medium, lit ? 0.96 : on ? 0.75 : 0.34), size = text.size()
            text.draw(at: NSPoint(x: shape.halves.minX, y: y - size.height / 2))
        }
        fill(CGRect(x: chart.minX, y: base, width: chart.width, height: 1), 0.2)
        let top = quick.cells.map { quick.counts.of(.bpm, Int($0.bpm)) }.max() ?? 0
        for cell in quick.cells {
            let count = quick.counts.of(.bpm, Int(cell.bpm))
            guard count > 0 else { continue }
            let from = snap(chart.minX + CGFloat(cell.from) * chart.width), to = snap(chart.minX + CGFloat(cell.to) * chart.width)
            let room = to - from, wide = min(18, room > 3 ? room - 1 : room)
            let high = max(1.5, (CGFloat(count) / CGFloat(max(1, top))).squareRoot() * tall)
            fill(CGRect(x: snap(from + (max(room, wide) - wide) / 2), y: base - snap(high), width: max(0.5, wide), height: snap(high)),
                 tone(.bpm, chosen: takes(spec, Int(cell.bpm)), next: next.map { takes($0, Int(cell.bpm)) }))
        }
        var taken = [ClosedRange<CGFloat>]()
        func place(_ text: NSAttributedString, _ middle: CGFloat) {
            let size = text.size(), x = min(max(middle - size.width / 2, chart.minX), chart.maxX - size.width), span = x - 5...x + size.width + 5
            guard !taken.contains(where: { $0.overlaps(span) }) else { return }
            taken.append(span)
            text.draw(at: NSPoint(x: x, y: 3))
        }
        for (spec, white) in [(next, 0.82), (Optional(spec), 0.96)] as [(QuickSpec?, CGFloat)] {
            guard let spec, spec.low > 0 else { continue }
            let words = quick.words(.bpm, QuickFilter(spec: spec)) ?? "", area = area(Int(spec.low), Int(spec.high))
            place(text(words, 10.5, .semibold, white), area?.midX ?? chart.midX)
        }
        for label in hills() { place(label.text, label.x) }
    }

    private func hills() -> [(x: CGFloat, text: NSAttributedString)] {
        let chart = shape.chart
        if labels.width == chart.width, labels.songs == quick.songs { return labels.texts }
        let most = quick.cells.map { quick.songs[Int($0.bpm)] }.max() ?? 0
        let ranked = quick.cells.sorted { (quick.songs[Int($0.bpm)], $1.bpm) > (quick.songs[Int($1.bpm)], $0.bpm) }
            .filter { Double(quick.songs[Int($0.bpm)]) >= Double(most) * 0.012 }.prefix(40)
        labels = (chart.width, quick.songs, ranked.map { (chart.minX + CGFloat($0.from + $0.to) / 2 * chart.width, text("\($0.bpm)", 10, .medium, 0.59)) })
        return labels.texts
    }

    private func drawKeys(_ spec: QuickSpec, _ next: QuickSpec?) {
        let keys = shape.keys, middle = keys.midY, band: CGFloat = camelot ? 6.5 : 10.5, tall: CGFloat = camelot ? 11 : 8
        if shape.rings.width > 0 {
            for (ring, words) in zip([-10.5, 10.5], camelot ? ["A", "B"] : ["m", "M"]) {
                let text = text(words, 9.5, .medium, 0.59), size = text.size()
                text.draw(at: NSPoint(x: shape.rings.minX, y: middle + CGFloat(ring) - size.height / 2))
            }
        }
        let top = (1...24).map { quick.counts.of(.key, $0) }.max() ?? 0
        for column in 0..<12 {
            let x = keys.minX + CGFloat(column) * shape.key
            var lit: CGFloat = 0
            for ring in 0...1 {
                let code = column + 1 + ring * 12, count = quick.counts.of(.key, code), chosen = Self.has(spec.keys, code)
                let white = tone(.key, chosen: chosen, next: next.map { Self.has($0.keys, code) })
                let high = count == 0 ? (white > 0.6 ? 2 : 1) : max(2, (CGFloat(count) / CGFloat(max(1, top))).squareRoot() * tall)
                let left = snap(x + 1), wide = snap(x + shape.key - 1) - left
                fill(CGRect(x: left, y: ring == 0 ? middle - band - snap(high) : middle + band, width: wide, height: snap(high)), count == 0 && white < 0.6 ? 0.2 : white)
                let own = next == nil ? (chosen ? 0.96 : spec.keys == 0 ? 0.59 : 0.5) : white > 0.6 ? 0.96 : spec.keys == 0 ? 0.59 : 0.5
                lit = max(lit, own)
                if !camelot {
                    let words = CueKernel.label("\(column + 1)\(ring == 0 ? "A" : "B")", camelot: false)
                    let text = text(ring == 0 ? String(words.dropLast()) : words, 8.5, own > 0.9 ? .semibold : .medium, own), size = text.size()
                    text.draw(at: NSPoint(x: x + (shape.key - size.width) / 2, y: middle + (ring == 0 ? -5 : 5) - size.height / 2))
                }
            }
            if camelot {
                let text = text("\(column + 1)", shape.key < 14 ? 9 : 10, lit > 0.9 ? .semibold : .medium, lit), size = text.size()
                text.draw(at: NSPoint(x: x + (shape.key - size.width) / 2, y: middle - size.height / 2))
            }
        }
    }

    private func drawStars(_ spec: QuickSpec, _ next: QuickSpec?) {
        let ratings = next?.ratings ?? spec.ratings, low = ratings == 0 ? 0 : ratings.trailingZeroBitCount, white: CGFloat = next == nil ? 0.96 : 0.82
        for star in 1...5 {
            symbol("star.fill", shape.star < 14 ? 10 : 11.5, .medium, ratings == 0 ? 0.45 : star <= low ? white : 0.24,
                   CGPoint(x: shape.stars.minX + (CGFloat(star) - 0.5) * shape.star, y: shape.stars.midY))
        }
        let mark = ratings == 1 ? "0" : low < 5 && ratings.nonzeroBitCount > 1 ? "+" : ""
        let text = text(mark, 12, .semibold, white), size = text.size()
        text.draw(at: NSPoint(x: shape.stars.maxX + 1, y: shape.stars.midY - size.height / 2 - 0.5))
    }

    private func drawDots(_ spec: QuickSpec, _ next: QuickSpec?) {
        let across = 8 / shape.lines, size: CGFloat = shape.lines > 1 ? 9 : 10.5
        for (n, color) in Self.strip.enumerated() {
            let center = CGPoint(x: shape.dots.minX + (CGFloat(n % across) + 0.5) * shape.dot, y: shape.dots.midY + (shape.lines == 1 ? 0 : n < across ? -8.5 : 8.5))
            let chosen = Self.has(UInt32(spec.colors), color), coming = next.map { Self.has(UInt32($0.colors), color) } ?? chosen
            let strong = chosen || coming || spec.colors == 0 && quick.counts.of(.color, color) > 0
            let ink = NSColor(cgColor: BrowserInk.palette[color])!
            ink.withAlphaComponent(strong ? 1 : 0.32).setFill()
            NSBezierPath(ovalIn: CGRect(x: center.x - size / 2, y: center.y - size / 2, width: size, height: size)).fill()
            if chosen || coming {
                let ring = NSBezierPath(ovalIn: CGRect(x: center.x - size / 2 - 2.25, y: center.y - size / 2 - 2.25, width: size + 4.5, height: size + 4.5))
                ring.lineWidth = 1.5
                NSColor(white: chosen && coming ? 0.96 : 0.59, alpha: 1).setStroke()
                ring.stroke()
            }
        }
    }

    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? {
        let now = quick.now, high = bounds.height
        func cell(_ area: CGRect, _ label: String, _ value: String, _ on: Bool = false, _ act: @escaping () -> Void) -> BrowserCell {
            let cell = BrowserCell()
            cell.setAccessibilityParent(self)
            cell.setAccessibilityRole(.button)
            cell.setAccessibilityFrameInParentSpace(area)
            cell.setAccessibilityLabel(label)
            cell.setAccessibilityValue(value)
            cell.setAccessibilitySelected(on)
            cell.act = act
            return cell
        }
        func choice(_ area: CGRect, _ label: String, _ part: QuickPart, _ value: Int, _ on: Bool) -> BrowserCell {
            cell(area, label, trackCount(quick.counts.of(part, value)), on) { [quick] in quick.press(part, value) }
        }
        var out = [cell(shape.halves, "Half and double time", quick.halves ? "On" : "Off", quick.halves) { [quick] in quick.flipHalves() }]
        out += quick.cells.compactMap { row in
            let bpm = Int(row.bpm)
            return quick.counts.of(.bpm, bpm) == 0 ? nil : area(bpm, bpm).map { choice($0, "\(bpm) BPM", .bpm, bpm, takes(now.spec, bpm)) }
        }
        for code in 1...24 {
            let area = CGRect(x: shape.keys.minX + CGFloat((code - 1) % 12) * shape.key, y: code > 12 ? high / 2 : 0, width: shape.key, height: high / 2)
            out.append(choice(area, QuickBar.key(code), .key, code, Self.has(now.spec.keys, code)))
        }
        for star in 1...5 {
            let area = CGRect(x: shape.stars.minX + CGFloat(star - 1) * shape.star, y: 0, width: shape.star, height: high)
            out.append(choice(area, star == 1 ? "1 star" : "\(star) stars", .rating, star, Self.has(UInt32(now.spec.ratings), star)))
        }
        let across = 8 / shape.lines, line = high / CGFloat(shape.lines)
        for (n, color) in Self.strip.enumerated() {
            let area = CGRect(x: shape.dots.minX + CGFloat(n % across) * shape.dot, y: CGFloat(n / across) * line, width: shape.dot, height: line)
            out.append(choice(area, TrackPalette.names[color], .color, color, Self.has(UInt32(now.spec.colors), color)))
        }
        out += now.parts.compactMap { part in
            shape.gap(after: part).map { area in cell(area, "Clear \(part.name) filter", quick.words(part, now) ?? "") { [quick] in quick.clear(part) } }
        }
        return out
    }
}

import AppKit
import SwiftUI

@MainActor enum KeyIcon {
    private static var drawn = [String: NSImage]()

    static func letter(_ act: String) -> String? {
        act.hasPrefix("hotcue.") && act.count == 8 ? act.suffix(1).uppercased() : nil
    }
    static func image(_ act: String, _ size: CGFloat) -> NSImage? {
        let name = "\(act) \(size)"
        if let known = drawn[name] { return known }
        let made = make(act, size)
        drawn[name] = made
        return made
    }
    nonisolated static func make(_ act: String, _ size: CGFloat) -> NSImage? {
        let made: NSImage? = switch act {
        case "memory.previous": marker(size, -1)
        case "memory.next": marker(size, 1)
        case "memory.set": marker(size, 0)
        case "quantize": magnet(size)
        case _ where act == "effect.toggle" || act.hasPrefix("stem.fx."): effect(size)
        case _ where act.hasPrefix("stem.") && act.hasSuffix(".drums"): drum(size)
        case "codex": CodexMark.image(size)
        default: symbol(act).flatMap { NSImage(systemSymbolName: $0, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: .semibold)) }
        }
        made?.isTemplate = true
        return made
    }

    nonisolated private static func marker(_ size: CGFloat, _ way: CGFloat) -> NSImage {
        let flag = CGSize(width: size * 0.92, height: size * 0.74), arm = size * 0.3, gap = size * 0.28, line = max(1.2, size * 0.17)
        let wide = way == 0 ? flag.width : flag.width + gap + arm + line, tall = size
        return NSImage(size: NSSize(width: ceil(wide), height: ceil(tall)), flipped: true) { box in
            guard let pen = NSGraphicsContext.current?.cgContext else { return false }
            let left = way < 0 ? box.maxX - flag.width : box.minX, top = box.midY - flag.height / 2
            pen.move(to: CGPoint(x: left, y: top))
            pen.addLine(to: CGPoint(x: left + flag.width, y: top))
            pen.addLine(to: CGPoint(x: left + flag.width / 2, y: top + flag.height))
            pen.closePath()
            pen.fillPath()
            if way != 0 {
                let tip = way < 0 ? box.minX + line / 2 : box.maxX - line / 2, back = tip - way * arm
                pen.setLineWidth(line)
                pen.setLineCap(.round)
                pen.setLineJoin(.round)
                pen.move(to: CGPoint(x: back, y: box.midY - arm))
                pen.addLine(to: CGPoint(x: tip, y: box.midY))
                pen.addLine(to: CGPoint(x: back, y: box.midY + arm))
                pen.strokePath()
            }
            return true
        }
    }

    nonisolated private static func magnet(_ size: CGFloat) -> NSImage {
        let wide = size * 0.9, arm = size * 0.26, radius = (wide - arm) / 2
        return NSImage(size: NSSize(width: ceil(wide), height: ceil(size)), flipped: true) { box in
            guard let pen = NSGraphicsContext.current?.cgContext else { return false }
            let (left, right) = (box.midX - radius, box.midX + radius), top = box.midY - size * 0.46, turn = box.midY + size * 0.46 - arm / 2 - radius
            pen.setLineWidth(arm)
            for (from, to) in [(top, top + size * 0.13), (top + size * 0.24, turn)] {
                for x in [left, right] { pen.move(to: CGPoint(x: x, y: from)); pen.addLine(to: CGPoint(x: x, y: to)) }
            }
            pen.move(to: CGPoint(x: left, y: turn - 0.2))
            pen.addLine(to: CGPoint(x: left, y: turn))
            pen.addArc(center: CGPoint(x: box.midX, y: turn), radius: radius, startAngle: .pi, endAngle: 0, clockwise: true)
            pen.addLine(to: CGPoint(x: right, y: turn - 0.2))
            pen.strokePath()
            return true
        }
    }
    nonisolated private static func drum(_ size: CGFloat) -> NSImage {
        let line = max(1.1, size * 0.13)
        return NSImage(size: NSSize(width: ceil(size * 1.1), height: ceil(size)), flipped: true) { box in
            guard let pen = NSGraphicsContext.current?.cgContext else { return false }
            let head = CGRect(x: box.minX + line / 2, y: box.minY + line / 2 + size * 0.06, width: box.width - line, height: size * 0.38), foot = box.maxY - line / 2 - head.height / 2 - size * 0.04
            pen.setLineWidth(line)
            pen.setLineCap(.round)
            pen.strokeEllipse(in: head)
            pen.move(to: CGPoint(x: head.minX, y: head.midY))
            pen.addLine(to: CGPoint(x: head.minX, y: foot))
            pen.addCurve(to: CGPoint(x: head.maxX, y: foot), control1: CGPoint(x: head.minX, y: foot + head.height * 0.66), control2: CGPoint(x: head.maxX, y: foot + head.height * 0.66))
            pen.addLine(to: CGPoint(x: head.maxX, y: head.midY))
            pen.strokePath()
            return true
        }
    }

    nonisolated private static func effect(_ size: CGFloat) -> NSImage {
        let font = NSFont.systemFont(ofSize: 20, weight: .semibold) as CTFont, scale = size * 0.78 / CTFontGetCapHeight(font), gap = size * 0.07
        let ink = CGMutablePath()
        for unit in "FX".utf16 {
            var unit = unit, glyph = CGGlyph()
            guard CTFontGetGlyphsForCharacters(font, &unit, &glyph, 1), let letter = CTFontCreatePathForGlyph(font, glyph, nil) else { continue }
            let own = letter.boundingBoxOfPath, left = ink.isEmpty ? 0 : ink.boundingBoxOfPath.maxX + gap
            ink.addPath(letter, transform: CGAffineTransform(translationX: left, y: 0).scaledBy(x: scale, y: scale).translatedBy(x: -own.minX, y: 0))
        }
        let area = ink.boundingBoxOfPath
        return NSImage(size: NSSize(width: ceil(area.width), height: ceil(size)), flipped: false) { box in
            guard let pen = NSGraphicsContext.current?.cgContext else { return false }
            pen.translateBy(x: box.midX - area.midX, y: box.midY - area.midY)
            pen.addPath(ink)
            pen.fillPath()
            return true
        }
    }

    nonisolated private static func symbol(_ act: String) -> String? {
        switch act {
        case "play": "play.fill"
        case "cue": "arrowtriangle.up.fill"
        case "start": "backward.end.fill"
        case "load.next": "forward.end.fill"
        case "load.previous": "backward.end.fill"
        case "load", "browse.open": "opticaldisc"
        case "eject": "eject.fill"
        case "double": "square.on.square"
        case "find": "scope"
        case "sync", "key.sync": "link"
        case "master": "m.circle"
        case "keylock": "music.note"
        case "slip": "arrow.up.right"
        case "reverse", "slip.reverse": "arrow.uturn.backward"
        case "tempo.up", "bend.faster", "zoom.in", "bpm.up", "key.up", "rows.larger": "plus"
        case "tempo.down", "bend.slower", "zoom.out", "bpm.down", "key.down", "rows.smaller": "minus"
        case "tempo.reset", "zoom.reset", "key.reset", "stem.reset", "channel.reset": "arrow.counterclockwise"
        case "memory.show": "list.triangle"
        case "memory.clear", "remove", "remove.all": "xmark"
        case "hotcue.panel.c": "pencil"
        case "loop", "loop.new", "reloop": "repeat"
        case "loop.in": "arrow.right.to.line"
        case "loop.out", "loop.out.exit": "arrow.left.to.line"
        case "loop.half": "divide"
        case "loop.double": "multiply"
        case "grid.show": "metronome"
        case "grid.set": "arrow.right.and.line.vertical.and.arrow.left"
        case "headphone.toggle": "headphones"
        case "decks", "pads": "square.grid.2x2.fill"
        case "search", "search.all": "magnifyingglass"
        case "browse.up", "select.up": "arrow.up"
        case "browse.down", "select.down": "arrow.down"
        case "preview": "speaker.wave.2.fill"
        case "undo": "arrow.uturn.left"
        case "redo": "arrow.uturn.right"
        case "settings": "gearshape.fill"
        case "record.toggle": "record.circle"
        case "mic.toggle": "mic.fill"
        case "mic.talkover": "waveform.and.mic"
        case "loop.in.out": "arrow.left.and.right"
        case "grid.back": "chevron.left"
        case "grid.forward": "chevron.right"
        case "headphone.split": "square.split.2x1"
        case "preview.back": "arrow.left"
        case "preview.forward": "arrow.right"
        case "filter": "line.3.horizontal.decrease"
        case "playlist.new": "text.badge.plus"
        case "playlist.previous": "chevron.up"
        case "playlist.next": "chevron.down"
        case "select.all": "checklist"
        case "menu": "ellipsis"
        case "tag": "tag.fill"
        case "taglist": "list.bullet"
        case "analyze": "waveform"
        case "analyze.key": "tuningfork"
        case "inspector": "sidebar.right"
        case "active": "checkmark.square"
        case "active.next": "arrow.right.square"
        case "stem.knobs": "slider.horizontal.3"
        case _ where act.hasPrefix("stem.double."): "square.on.square"
        case _ where act.hasPrefix("stem."): part(act.components(separatedBy: ".").last ?? "")
        default: act.hasPrefix("jump.") || act.hasPrefix("seek.") ? act.contains("back") ? "arrow.left" : "arrow.right" : act.hasPrefix("loop.beats") ? "repeat" : nil
        }
    }
    nonisolated private static func part(_ name: String) -> String? {
        switch name {
        case "vocals", "acapella": "music.mic"
        case "melody", "instrumental": "pianokeys"
        case "bass": "hifispeaker.fill"
        case "music": "music.quarternote.3"
        default: nil
        }
    }
}

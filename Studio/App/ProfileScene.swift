import AppKit
import SwiftUI
import StudioKit

struct ProfileState: Equatable {
    var shown: Int
    var playing: Bool
    var lit: String?
    var hot, memory: Bool
}

struct ProfileScene: NSViewRepresentable {
    static let counts: CGFloat = 20, height: CGFloat = 92, badge: CGFloat = 14, sweep = 1.5
    let profile: CueProfile
    let track: ProfileTrack
    let plan: ProfilePlan
    let state: ProfileState
    let replay: () -> Void

    func makeNSView(context: Context) -> ProfileCanvas { ProfileCanvas(profile, track, plan, state) }
    func updateNSView(_ view: ProfileCanvas, context: Context) {
        view.replay = context.environment.isEnabled ? replay : nil
        view.show(state)
    }
    static func ink(_ slot: String, _ plan: ProfilePlan, _ track: ProfileTrack) -> CGColor {
        let bar = plan.hot[slot] ?? 0
        return plan.voiced(plan.memory.last { $0 <= bar } ?? bar, among: plan.memory, on: track) ? DeckPaint.pink : DeckPaint.blue
    }
}

final class ProfileCanvas: NSView {
    private struct Cue {
        let rule: CueProfile.Hot
        let step, order: Int
        let x, from: CGFloat
        let flag = CALayer(), stem = CALayer(), span = CALayer()
        let flagFade = CALayer(), stemFade = CALayer(), spanFade = CALayer()
    }
    private struct Mark {
        let fade = CALayer(), body = CALayer()
    }

    var replay: (() -> Void)?
    private let profile: CueProfile, track: ProfileTrack, plan: ProfilePlan, steps: [ProfileStep]
    private var state: ProfileState
    private var cues = [Cue](), marks = [Mark]()
    private var bright = CALayer(), head = CALayer()
    private var built = (width: CGFloat(0), scale: CGFloat(0))
    private var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    override var isFlipped: Bool { true }

    init(_ profile: CueProfile, _ track: ProfileTrack, _ plan: ProfilePlan, _ state: ProfileState) {
        (self.profile, self.track, self.plan, self.state) = (profile, track, plan, state)
        steps = profile.steps
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
    }
    required init?(coder: NSCoder) { nil }

    override func mouseDown(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) { if bounds.contains(convert(event.locationInWindow, from: nil)) { replay?() } }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); needsLayout = true }
    override func layout() {
        super.layout()
        guard bounds.width > 1, built != (bounds.width, scale) else { return }
        built = (bounds.width, scale)
        quietly { build(); apply(from: nil) }
    }

    func show(_ next: ProfileState) {
        guard next != state else { return }
        let old = state
        state = next
        if !cues.isEmpty { quietly { apply(from: old) } }
    }

    private func quietly(_ change: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        change()
        CATransaction.commit()
    }
    private func x(_ bar: Int) -> CGFloat { bounds.width * CGFloat(bar) / CGFloat(track.bars) }

    private func build() {
        guard let root = layer else { return }
        root.sublayers?.forEach { $0.removeFromSuperlayer() }
        let width = bounds.width, height = ProfileScene.height, top = ProfileScene.counts, badge = ProfileScene.badge
        let wave = ProfileWave.image(track, CGSize(width: width, height: height), scale)
        let dim = CALayer()
        (bright, head) = (CALayer(), CALayer())
        for layer in [dim, bright] {
            layer.contents = wave
            layer.anchorPoint = .zero
            layer.position = CGPoint(x: 0, y: top)
            layer.bounds = CGRect(x: 0, y: 0, width: width, height: height)
            root.addSublayer(layer)
        }
        dim.opacity = 0.3
        root.addSublayer(lines())
        cues = plan.places(profile, on: track).map(cue)
        marks = plan.memory.map(mark)
        for cue in cues { root.addSublayer(cue.spanFade) }
        for cue in cues { root.addSublayer(cue.stemFade) }
        for mark in marks { root.addSublayer(mark.fade) }
        for cue in cues { root.addSublayer(cue.flagFade) }
        head.backgroundColor = .white
        head.bounds = CGRect(x: 0, y: 0, width: 2, height: height - badge - 2)
        head.position = CGPoint(x: width, y: top + badge + 2 + head.bounds.height / 2)
        head.opacity = 0
        root.addSublayer(head)
    }

    private func lines() -> CALayer {
        let path = CGMutablePath(), shape = CAShapeLayer()
        let breaks = [0] + plan.leads.values.map(\.upperBound).sorted() + [track.bars]
        for (a, b) in zip(breaks, breaks.dropFirst()) {
            for bar in stride(from: a, to: b, by: profile.phrase) where bar > 0 {
                path.addRect(CGRect(x: (x(bar) * 2).rounded() / 2, y: ProfileScene.counts + 16, width: 0.5, height: ProfileScene.height - 16))
            }
        }
        shape.path = path
        shape.fillColor = CGColor(gray: 1, alpha: 0.4)
        return shape
    }

    private func text(_ string: String, _ weight: NSFont.Weight, _ color: CGColor, _ frame: CGRect) -> CATextLayer {
        let layer = CATextLayer(), font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: weight)
        let line = ceil(font.ascender - font.descender)
        layer.string = NSAttributedString(string: string, attributes: [.font: font, .foregroundColor: color])
        layer.alignmentMode = .center
        layer.contentsScale = scale
        layer.frame = CGRect(x: frame.minX, y: frame.midY - line / 2 - 0.5, width: frame.width, height: line)
        return layer
    }

    private func cue(_ place: ProfilePlace) -> Cue {
        let rule = place.cue, at = place.at, step = profile.step(of: rule.slot)
        let base = rule.from.flatMap { plan.hot[$0] } ?? at, badge = ProfileScene.badge, top = ProfileScene.counts
        let cue = Cue(rule: rule, step: step, order: steps[step - 1].slots.firstIndex(of: rule.slot) ?? 0, x: x(at), from: x(base))
        let ink = ProfileScene.ink(rule.slot, plan, track)

        cue.flag.bounds = CGRect(x: 0, y: 0, width: badge, height: badge)
        cue.flag.position = CGPoint(x: cue.x, y: top + badge / 2)
        cue.flag.backgroundColor = place.set ? ink : .black
        cue.flag.borderColor = NSColor(Theme.tertiary).cgColor
        cue.flag.borderWidth = place.set ? 0 : 1
        cue.flag.addSublayer(text(rule.slot, .bold, place.set ? .black : NSColor(Theme.secondary).cgColor, cue.flag.bounds))

        cue.stem.anchorPoint = CGPoint(x: 0.5, y: 0)
        cue.stem.bounds = CGRect(x: 0, y: 0, width: 4, height: ProfileScene.height - badge)
        cue.stem.position = CGPoint(x: cue.x, y: top + badge)
        cue.stem.backgroundColor = .black
        let core = CALayer()
        core.frame = CGRect(x: 1.25, y: 0, width: 1.5, height: cue.stem.bounds.height)
        core.backgroundColor = ink
        cue.stem.addSublayer(core)
        cue.stem.isHidden = !place.set

        let lead = rule.extended == true ? rule.from.flatMap { plan.leads[$0]?.lowerBound } ?? base : base, left = min(cue.x, cue.from)
        cue.span.masksToBounds = true
        cue.span.anchorPoint = CGPoint(x: at < base ? 1 : 0, y: 0)
        cue.span.bounds = CGRect(x: 0, y: 0, width: abs(cue.from - cue.x), height: top)
        cue.span.position = CGPoint(x: cue.from, y: 0)
        if at != base { ruler("\(abs(lead - at))", x(at) - left, x(lead) - left, in: cue.span) }
        if lead != base { ruler("+\(abs(base - lead))", x(lead) - left, x(base) - left, in: cue.span) }

        cue.flagFade.addSublayer(cue.flag)
        cue.stemFade.addSublayer(cue.stem)
        cue.spanFade.addSublayer(cue.span)
        return cue
    }

    private func ruler(_ string: String, _ from: CGFloat, _ to: CGFloat, in span: CALayer) {
        let box = CGRect(x: min(from, to), y: 0, width: abs(to - from), height: 14), gap = 9 + 7 * CGFloat(string.count)
        if box.width > 30 {
            let path = CGMutablePath(), line = CAShapeLayer(), middle = box.midY + 0.5
            for (edge, inner) in [(box.minX + 3.5, box.midX - gap / 2), (box.maxX - 3.5, box.midX + gap / 2)] {
                path.addLines(between: [CGPoint(x: edge, y: middle - 3.5), CGPoint(x: edge, y: middle + 3.5)])
                path.addLines(between: [CGPoint(x: edge, y: middle), CGPoint(x: inner, y: middle)])
            }
            line.path = path
            line.fillColor = nil
            line.strokeColor = NSColor(Theme.tertiary).cgColor
            line.lineWidth = 1
            span.addSublayer(line)
        }
        span.addSublayer(text(string, .medium, CGColor(gray: 0.96, alpha: 1), box.insetBy(dx: -6, dy: 0)))
    }

    private func mark(_ bar: Int) -> Mark {
        let mark = Mark(), side = ProfileScene.badge, top = side + 5, tall = ProfileScene.height - top
        let color = plan.voiced(bar, among: plan.memory, on: track) ? DeckPaint.pink : DeckPaint.memoryBlue
        mark.body.bounds = CGRect(x: 0, y: 0, width: side, height: tall)
        mark.body.position = CGPoint(x: x(bar), y: ProfileScene.counts + top + tall / 2)
        for (width, fill) in [(CGFloat(5), CGColor.black), (2, color)] {
            let line = CALayer()
            line.frame = CGRect(x: (side - width) / 2, y: 0, width: width, height: tall)
            line.backgroundColor = fill
            mark.body.addSublayer(line)
        }
        let cap = CAShapeLayer()
        cap.path = DeckPaint.marker(side / 2, 0, side, side * DeckPaint.markerRatio)
        cap.fillColor = color
        cap.strokeColor = .black
        cap.lineWidth = 0.75
        mark.body.addSublayer(cap)
        mark.fade.addSublayer(mark.body)
        return mark
    }

    private func fade(_ slot: String) -> Float {
        guard state.hot else { return 0.25 }
        return state.lit == nil || state.lit == slot || profile.hot.contains { $0.slot == state.lit && $0.from == slot } ? 1 : 0.3
    }

    private func apply(from old: ProfileState?) {
        let instant = old == nil || state.shown == 0, start = state.playing && old?.shown == 0 && state.shown == 1
        let quick = instant ? 0 : 0.12
        if start { sweep() } else if !(state.playing && state.shown == 1) {
            bright.removeAllAnimations()
            head.removeAllAnimations()
            let part: CGFloat = state.shown == 0 ? 0 : 1
            bright.bounds.size.width = bounds.width * part
            bright.contentsRect.size.width = part
        }
        for cue in cues {
            let on = state.shown >= cue.step, was = !instant && (old?.shown ?? 0) >= cue.step, full = abs(cue.from - cue.x)
            move(cue.flagFade, "opacity", fade(cue.rule.slot), quick)
            move(cue.stemFade, "opacity", fade(cue.rule.slot), quick)
            move(cue.spanFade, "opacity", (state.lit == cue.rule.slot ? 1 : state.lit == nil ? 0.7 : 0.25) * (state.hot ? 1 : 0.35), quick)
            guard on != was || instant else { continue }
            let first = cue.step == 1, time = !on ? quick : instant ? 0 : first ? 0.25 : 0.55
            let delay = !on || instant ? 0 : first ? state.playing ? ProfileScene.sweep * cue.x / bounds.width : 0 : 0.28 * Double(cue.order)
            move(cue.flag, "opacity", on ? 1 : 0, time, delay)
            if on { move(cue.flag, "position.x", cue.x, time, delay, from: cue.from, .easeInEaseOut) }
            move(cue.stem, "transform.scale.y", on ? 1 : 0, first ? time : time * 0.7, first ? delay : delay + (time > 0 && on ? 0.45 : 0))
            let hidden = CGRect(x: cue.from > cue.x ? full : 0, y: 0, width: 0, height: ProfileScene.counts)
            move(cue.span, "bounds", NSValue(rect: on ? CGRect(x: 0, y: 0, width: full, height: ProfileScene.counts) : hidden), time, delay, .easeInEaseOut)
        }
        let filled = state.shown >= steps.count, before = !instant && (old?.shown ?? 0) >= steps.count
        for (index, mark) in marks.enumerated() {
            move(mark.fade, "opacity", state.memory ? state.lit == nil ? 1 : 0.3 : 0.2, quick)
            guard filled != before || instant else { continue }
            let delay = filled && !instant ? 0.09 * Double(index) : 0
            move(mark.body, "opacity", filled ? 1 : 0, filled && !instant ? 0.3 : quick, delay)
            if filled { move(mark.body, "transform.translation.y", 0, instant ? 0 : 0.3, delay, from: -5) }
        }
    }

    private func sweep() {
        let time = ProfileScene.sweep
        move(bright, "bounds.size.width", bounds.width, time, from: 0, .linear)
        move(bright, "contentsRect.size.width", 1, time, from: 0, .linear)
        move(head, "position.x", bounds.width, time, from: 0, .linear)
        let seen = CABasicAnimation(keyPath: "opacity")
        (seen.fromValue, seen.toValue, seen.duration) = (1, 1, time)
        head.add(seen, forKey: "opacity")
    }

    private func move(_ layer: CALayer, _ path: String, _ value: Any, _ time: Double, _ delay: Double = 0, from: Any? = nil, _ curve: CAMediaTimingFunctionName = .easeOut) {
        let old = from ?? layer.presentation()?.value(forKeyPath: path) ?? layer.value(forKeyPath: path)
        layer.setValue(value, forKeyPath: path)
        layer.removeAnimation(forKey: path)
        guard time > 0, !(from == nil && (old as? NSObject)?.isEqual(value) == true) else { return }
        let animation = CABasicAnimation(keyPath: path)
        animation.fromValue = old
        animation.duration = time
        animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + delay
        animation.fillMode = .backwards
        animation.timingFunction = CAMediaTimingFunction(name: curve)
        layer.add(animation, forKey: path)
    }
}

struct ProfileBar: NSViewRepresentable {
    let done: Bool
    let time: Double

    final class Bar: NSView {
        let fill = CALayer()
        var done: Bool?
        override func layout() {
            super.layout()
            fill.frame = CGRect(x: 0, y: 0, width: done == true ? bounds.width : 0, height: bounds.height)
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        func set(_ next: Bool, _ time: Double) {
            guard next != done else { return }
            let first = done == nil
            done = next
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            fill.frame.size.width = next ? bounds.width : 0
            CATransaction.commit()
            fill.removeAllAnimations()
            guard next, !first, time > 0 else { return }
            let grow = CABasicAnimation(keyPath: "bounds.size.width")
            (grow.fromValue, grow.duration) = (0, time)
            fill.add(grow, forKey: "grow")
        }
    }
    func makeNSView(context: Context) -> Bar {
        let bar = Bar()
        bar.wantsLayer = true
        bar.layer?.backgroundColor = NSColor(Theme.faint).cgColor
        bar.layer?.cornerRadius = 1
        bar.layer?.masksToBounds = true
        bar.fill.anchorPoint = .zero
        bar.fill.actions = ["bounds": NSNull(), "position": NSNull()]
        bar.fill.backgroundColor = NSColor(Theme.secondary).cgColor
        bar.layer?.addSublayer(bar.fill)
        return bar
    }
    func updateNSView(_ bar: Bar, context: Context) { bar.set(done, time) }
}

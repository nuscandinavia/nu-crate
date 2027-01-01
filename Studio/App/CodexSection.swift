import SwiftUI
import StudioKit

struct CodexSection<Control: View>: View {
    var status: String?
    var issue = false
    let live, working, levels, usage: Bool
    let waiting: Int
    let usable: Bool
    let turn: (Bool) -> Bool
    @ViewBuilder let control: () -> Control
    @AppStorage(CodexLink.key) private var on = CodexLink.used

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 14) {
                Text(CodexOffer.name).font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
                if let status { Text(status).font(Theme.text(13)).foregroundStyle(issue ? Theme.secondary : Theme.tertiary).lineLimit(1) }
                Spacer(minLength: 0)
                control()
            }.frame(minHeight: 34).background(CodexSpot())
            CodexSketch(live: live, working: working).frame(height: 104)
            Text(CodexOffer.words).font(Theme.text(13)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
            if levels { CodexLevels(waiting: waiting, live: usage, turn: turn).padding(.top, 10) }
            if on, levels { NotesWaiting(usable: usable) }
        }
    }
}

struct CodexSpot: NSViewRepresentable {
    @MainActor static var sought = false
    @MainActor static func open() { (SettingsPage.wanted, sought) = (.analysis, true) }

    final class Spot: NSView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func layout() {
            super.layout()
            guard CodexSpot.sought, enclosingScrollView != nil else { return }
            CodexSpot.sought = false
            DispatchQueue.main.async { [weak self] in
                guard let self, let scroll = enclosingScrollView, let page = scroll.documentView else { return }
                let clip = scroll.contentView, top = convert(bounds, to: page), above = page.isFlipped ? top.minY : page.bounds.height - top.maxY
                clip.scroll(to: NSPoint(x: 0, y: min(max(0, above - 24), max(0, page.bounds.height - clip.bounds.height))))
                scroll.reflectScrolledClipView(clip)
            }
        }
    }
    func makeNSView(context: Context) -> Spot { Spot() }
    func updateNSView(_ view: Spot, context: Context) {}
}

struct CodexWeek: View {
    let plan: CodexPlan
    let long: CodexPlan.Window
    let hold: Double
    let adds: Double
    var line: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Canvas { g, size in draw(g, size) }.frame(height: 12).animation(.easeOut(duration: 0.14), value: adds).accessibilityHidden(true)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 18) { parts; Spacer(minLength: 0); more }
                VStack(alignment: .leading, spacing: 4) { HStack(spacing: 18) { parts }; more }
            }.font(Theme.text(13)).monospacedDigit().lineLimit(1)
        }
    }

    @ViewBuilder private var parts: some View {
        ForEach(plan.windows.sorted { $0.minutes > $1.minutes }, id: \.minutes) { window in
            let main = window == long
            HStack(spacing: 7) {
                Text(window.name).foregroundStyle(Theme.tertiary)
                Text(main ? Self.said(window) : "\(Int(window.used.rounded()))%").foregroundStyle(main ? Theme.secondary : Theme.tertiary)
            }.fixedSize().help(Self.said(window, whole: true) + (main && hold > 0 ? " · automatic checks pause at \(Int(hold))%" : ""))
                .accessibilityElement(children: .ignore).accessibilityLabel("\(window.name) \(Self.said(window, whole: true))")
        }
    }
    @ViewBuilder private var more: some View {
        if let line { Text(line).foregroundStyle(adds > 0 || plan.pause != nil ? Theme.ink : Theme.tertiary).fixedSize() }
    }

    private func draw(_ g: GraphicsContext, _ size: CGSize) {
        let bar = CGRect(x: 0, y: 3, width: size.width, height: 6), used = size.width * min(1, long.used / 100), next = size.width * min(adds, 100 - long.used) / 100
        g.drawLayer { g in
            g.clip(to: Path(roundedRect: bar, cornerRadius: 3))
            g.fill(Path(bar), with: .color(Color(white: 0.16)))
            g.fill(Path(CGRect(x: 0, y: bar.minY, width: used, height: bar.height)), with: .color(Color(white: 0.5)))
            if next > 0 { g.fill(Path(CGRect(x: used + 1.5, y: bar.minY, width: max(1.5, next - 1.5), height: bar.height)), with: .color(StudioInk.ink)) }
        }
        if hold > 0 {
            let x = (size.width * hold / 100).rounded()
            g.fill(Path(CGRect(x: x - 1.5, y: 0, width: 4, height: 12)), with: .color(.black))
            g.fill(Path(CGRect(x: x, y: 0, width: 1, height: 12)), with: .color(StudioInk.second))
        }
    }

    static func said(_ window: CodexPlan.Window, whole: Bool = false, _ now: Date = Date()) -> String {
        let used = "\(Int(window.used.rounded()))% used", end = Date(timeIntervalSince1970: Double(window.resets)), left = end.timeIntervalSince(now)
        guard left > 0 else { return used }
        let day = end.formatted(.dateTime.day().month(.abbreviated)), time = end.formatted(date: .omitted, time: .shortened)
        return used + " · resets " + (whole && left > 20 * 3600 ? day + " " + time : left > 20 * 3600 ? day : time)
    }
}

struct CodexSketch: View {
    let live, working: Bool
    private static let sent = ["BPM", "Grid", "Cues", "Key", "Genre"]
    private static let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 30, paused: !working)) { time in
            Canvas { g, size in draw(g, size, working ? time.date.timeIntervalSinceReferenceDate : nil) }
        }
        .background(Theme.paper).clipShape(Self.shape).overlay(Self.shape.strokeBorder(Theme.faint))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(live ? "This Mac sends BPM, grid, cues, key and genre to Codex" : "Nothing is sent to Codex")
    }

    private func draw(_ g: GraphicsContext, _ size: CGSize, _ time: Double?) {
        let ink = Color(white: 0.96), quiet = Color(white: live ? 0.75 : 0.5), middle: CGFloat = 42, foot = size.height - 19
        let wave = CGRect(x: 24, y: middle - 19, width: 148, height: 38), tile = CGRect(x: size.width - 24 - 44, y: middle - 22, width: 44, height: 44)
        func words(_ text: String, _ size: CGFloat, _ color: Color) -> GraphicsContext.ResolvedText { g.resolve(Text(text).font(Theme.text(size)).foregroundStyle(color)) }

        let marks = [0.0, 0.3, 0.56, 0.74].map { (wave.minX + wave.width * $0).rounded() }
        for n in 0..<Int(wave.width / 3) where !marks.contains(where: { abs(wave.minX + CGFloat(n) * 3 - $0) < 4 }) {
            let bar = Double(n) / (wave.width / 3), drop = bar > 0.3 && bar < 0.56 || bar > 0.74
            let level = (drop ? 0.95 : 0.42) * (0.62 + 0.38 * abs(sin(Double(n) * 1.9) * cos(Double(n) * 0.7)))
            let tall = max(2, wave.height * level)
            g.fill(Path(roundedRect: CGRect(x: wave.minX + CGFloat(n) * 3, y: middle - tall / 2, width: 1.5, height: tall), cornerRadius: 0.75), with: .color(Color(white: drop ? 0.85 : 0.45)))
        }
        for x in marks {
            g.fill(Path(CGRect(x: x, y: wave.minY - 5, width: 1, height: wave.height + 10)), with: .color(ink))
            g.fill(Path(CGRect(x: x, y: wave.minY - 5, width: 5, height: 5)), with: .color(ink))
        }

        let from = wave.maxX + 18, to = tile.minX - 16
        var line = Path()
        line.move(to: CGPoint(x: from, y: middle))
        line.addLine(to: CGPoint(x: to, y: middle))
        g.stroke(line, with: .color(Color(white: live ? 0.55 : 0.3)), style: StrokeStyle(lineWidth: 1, dash: live ? [] : [3, 5]))
        if let time {
            for n in 0..<3 {
                let x = from + (to - from) * CGFloat((time / 2.4 + Double(n) / 3).truncatingRemainder(dividingBy: 1))
                g.fill(Path(ellipseIn: CGRect(x: x - 2.5, y: middle - 2.5, width: 5, height: 5)), with: .color(ink))
            }
        }
        let labels = Self.sent.map { words($0, 12.5, quiet) }, widths = labels.map { $0.measure(in: size).width }
        let gap = (to - from - widths.reduce(0, +)) / CGFloat(labels.count + 1)
        var x = from + gap
        for (label, width) in zip(labels, widths) {
            g.fill(Path(CGRect(x: x - 9, y: middle - 11, width: width + 18, height: 22)), with: .color(.black))
            g.draw(label, at: CGPoint(x: x + width / 2, y: middle), anchor: .center)
            x += width + gap
        }

        g.fill(CodexMark().path(in: tile), with: .color(live ? ink : Color(white: 0.42)))

        g.draw(words("This Mac", 12.5, Color(white: 0.75)), at: CGPoint(x: wave.midX, y: foot), anchor: .center)
        g.draw(words("Codex", 12.5, quiet), at: CGPoint(x: tile.midX, y: foot), anchor: .center)
    }
}

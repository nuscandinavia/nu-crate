import AppKit
import SwiftUI
import StudioKit

final class IntroCover: @unchecked Sendable {
    private var levels: [IntroRenderer.Level]
    init(_ image: CGImage) { levels = IntroRenderer.levels(image) }
    func take() -> [IntroRenderer.Level] {
        defer { levels = [] }
        return levels
    }
}

struct IntroStems: Equatable {
    enum Model: String {
        case here, needed, loading, absent
        var open: Bool { self == .needed || self == .loading }
    }
    var on = false, ask = false, theirs = false, model = Model.here
    var json: [String: Any] { ["on": on, "ask": ask, "theirs": theirs, "model": model.rawValue] }
}

struct IntroAuto: Equatable {
    var on = false, ask = false, told = false
    var json: [String: Any] { ["on": on, "ask": ask, "told": told] }
}

struct IntroFacts {
    enum Found: String { case reading, ready, empty, missing, failed }
    var found = Found.reading
    var songs = 0, playlists = 0
    var progress: (done: Int, of: Int)?
    var covers = [IntroCover]()
    var waveforms = [[Float]]()
    var settings = [(name: String, value: String)]()
    var title = "", help = ""
    var stems = IntroStems(), assist = IntroAssist(), auto = IntroAuto()
}

@MainActor struct IntroActions {
    var keys: (Bool) -> String = { theirs in
        KeyboardPlans.shared.tell(["ask": "choose", "template": theirs ? "rekordbox" : "zk"])
        return ""
    }
    var stems: (Bool) -> IntroStems.Model = { _ in .here }
    var assist: (Bool) -> IntroAssist = { IntroAssist(on: $0) }
    var codex: (IntroAssist.State) -> Void = { _ in }
    var look: () async -> Void = {}
    var auto: (Bool) -> Void = { _ in }
    var retry: (() -> Void)?
    var open: () -> Void = {}
    var finish: () -> Void = {}
}

struct IntroLook: Equatable {
    var unit = 1.0, caption = 0.0, rows = SIMD4<Double>(), line = SIMD4<Double>()
    var skip = 0.0, keys = 0.0, next = 0.0, list = 0.0, start = 0.0, retry = 0.0, whole = 0.0, stems = 0.0, assist = 0.0
    var step = 0

    init() {}
    init(_ s: IntroState, steps: Bool, failed: Bool) {
        func rise(_ from: Double, _ long: Double) -> Double {
            let k = min(max((s.beat - from) / long, 0), 1)
            return k * k * (3 - 2 * k)
        }
        func round(_ v: Double) -> Double { (v * 64).rounded() / 64 }
        let stay = s.veil * (1 - min(s.leave, 1)), close = 1 - rise(s.list - 1, 1), typed = 1 - rise(s.stems - 1, 1)
        (unit, caption, step) = (s.unit, s.caption, Int(s.step))
        rows = SIMD4(s.rows.x, s.rows.y, s.rows.z, s.rows.w)
        line = SIMD4(s.line.x, s.line.y, s.line.z, s.line.w)
        whole = round(stay)
        let first = introStep(0) + 3
        skip = round(rise(first, 2) * close * stay)
        keys = round(rise(s.split + 4, 2) * typed * stay)
        next = round((s.tried ? typed : steps ? rise(first, 2) * close : 0) * stay)
        stems = round(rise(s.stems + 3.2, 1.5) * (1 - rise(s.assist - 1.4, 0.9)) * stay)
        assist = round(rise(s.assist + 2, 1.5) * (1 - rise(s.list - 2.6, 0.9)) * stay)
        list = round(rise(s.list + 1.6, 1.6) * stay)
        start = round(rise(s.list + 3, 1.6) * stay)
        retry = failed ? round(rise(18, 2) * (1 - rise(40, 1)) * stay) : 0
    }
}

@MainActor final class IntroStory: ObservableObject {
    static let chapters = [(name: "Your library", step: 1), (name: "Analysis", step: 2), (name: "Keys", step: 8), (name: "Stems", step: stems), (name: CodexOffer.name, step: assist), (name: "Rekordbox settings", step: last)]
    static let stems = 12, assist = 13, last = 14
    let core: OpaquePointer, renderer: IntroRenderer
    @Published private(set) var look = IntroLook()
    @Published private(set) var theirs = false
    private(set) var facts = IntroFacts()
    private(set) var state = IntroState()
    let actions: IntroActions
    var wake: () -> Void = {}
    private var codes = [UInt16: Int](), down = [UInt16: Int](), covers = 0, waves = 0
    private var spare = 0.0, tabbed = false, steps = false, opened = false, ended = false

    init?(actions: IntroActions? = nil, atlas: (width: Int, height: Int) = IntroRenderer.atlas) {
        guard let renderer = IntroRenderer(atlas: atlas, brand: Theme.brandNSFont), let core = introOpen() else { return nil }
        (self.core, self.renderer, self.actions) = (core, renderer, actions ?? IntroActions())
        layout()
        show(facts)
    }
    deinit { introClose(core) }

    private func send(_ value: Any, _ to: (OpaquePointer, UnsafePointer<CChar>) -> Void) {
        guard let bytes = try? JSONSerialization.data(withJSONObject: value), let text = String(data: bytes, encoding: .utf8) else { return }
        text.withCString { to(core, $0) }
    }

    func show(_ next: IntroFacts) {
        if next.stems != facts.stems || next.assist != facts.assist || next.auto != facts.auto { objectWillChange.send() }
        facts = next
        while covers < min(next.covers.count, IntroRenderer.layers) {
            renderer.cover(next.covers[covers].take(), at: covers)
            let wave = next.waveforms.indices.contains(covers) ? next.waveforms[covers] : []
            wave.withUnsafeBufferPointer { introWave(core, $0.baseAddress, UInt64($0.count / 3)) }
            covers += 1
        }
        send(["found": next.found.rawValue, "songs": next.progress?.done ?? next.songs, "playlists": next.playlists, "whole": next.progress?.of ?? 0, "covers": covers,
              "settings": next.settings.prefix(8).map { [$0.name, $0.value] }, "spare": spare, "rules": rules,
              "title": next.title, "help": next.help, "own": KeyboardPlans.shared.template == .user, "stems": next.stems.json, "assist": next.assist.json, "auto": next.auto.json] as [String: Any], introFacts)
        refresh()
        wake()
    }
    var rules = [[Double]]()
    func room(_ height: Double) {
        guard abs(height - spare) > 0.5 else { return }
        spare = height
        show(facts)
    }

    private func layout(said: [String]? = nil) {
        let keys = IntroKeys()
        if theirs != (keys.template != .zk) { theirs.toggle() }
        codes = keys.codes
        down = [:]
        var words: [String: Any] = ["keys": keys.json, "split": keys.template == .zk]
        words["said"] = said
        send(words, introKeys)
    }
    func choose(theirs next: Bool) {
        guard next != theirs else { return }
        let note = actions.keys(next)
        layout(said: next ? ["Rekordbox keyboard layout.", note] : ["ZK SPLIT.", "1 deck. 1 hand."])
        show(facts)
    }

    private(set) var answered = false
    var asking: Bool { facts.stems.ask && look.stems > 0.5 && Int(state.step) == Self.stems }
    func stems(_ on: Bool) {
        guard facts.stems.model != .absent else { return }
        let asked = facts.stems.ask
        var next = facts
        (next.stems.on, next.stems.ask) = (on, false)
        answered = true
        next.stems.model = actions.stems(on)
        if asked { introMove(core, 9, on ? 1 : 0); tabbed = false }
        show(next)
        if !asked { said(words) }
    }

    func assist(_ on: Bool) {
        guard on != facts.assist.on else { return }
        var next = facts
        next.assist = actions.assist(on)
        show(next)
        said(words)
    }

    var turning: Bool { facts.auto.ask && look.start > 0.5 && Int(state.step) == Self.last }
    func auto(_ on: Bool) {
        guard facts.auto.ask else { return }
        var next = facts
        next.auto = IntroAuto(on: on, told: true)
        actions.auto(on)
        introMove(core, 10, on ? 1 : 0)
        tabbed = false
        show(next)
        said(words)
    }

    func advance(_ seconds: Double) {
        introTick(core, seconds)
        refresh()
        if state.leaving, !opened { opened = true; actions.open() }
        if state.over, !ended { ended = true; actions.finish() }
    }
    func pace(_ on: Bool) { steps = on; introMove(core, 7, on ? 1 : 0); refresh() }
    func hold(_ on: Bool, for controls: KeyPath<IntroLook, Double>) {
        guard look[keyPath: controls] >= 0.5 else { return }
        introMove(core, 8, on ? 1 : 0)
        refresh()
        wake()
    }

    private func refresh() {
        let before = state.step
        introState(core, &state)
        let next = IntroLook(state, steps: steps, failed: facts.found == .failed && actions.retry != nil)
        if next != look { look = next }
        if state.step != before { announce() }
    }

    var words: String {
        var count: UInt64 = 0
        guard let text = introSay(core, &count) else { return "" }
        return String(decoding: UnsafeBufferPointer(start: text, count: Int(count)), as: UTF8.self)
    }
    var said: (String) -> Void = { text in
        guard NSWorkspace.shared.isVoiceOverEnabled, let window = NSApp.mainWindow else { return }
        NSAccessibility.post(element: window, notification: .announcementRequested, userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }
    private func announce() { said(words) }
    var walks = { NSApp.isFullKeyboardAccessEnabled }

    func next() { introMove(core, 1, 0); refresh(); wake() }
    func finish() { introMove(core, 2, 0); refresh(); wake() }
    func go(_ step: Int) { introMove(core, 5, Double(step)); refresh(); wake() }
    @discardableResult func back() -> Bool {
        defer { refresh(); wake() }
        return introMove(core, 0, 0)
    }
    func lift() {
        down = [:]
        introMove(core, 4, 0)
        introMove(core, 8, 0)
    }

    func hear(_ event: NSEvent) -> Bool {
        if event.type == .leftMouseDown { tabbed = false; return false }
        guard !state.over else { return false }
        defer { wake() }
        let flags = event.modifierFlags.intersection([.shift, .option, .command, .control])
        if event.type == .flagsChanged {
            introShift(core, flags.contains(.shift))
            refresh()
            return false
        }
        let code = event.keyCode
        if event.type == .keyUp {
            guard let key = down.removeValue(forKey: code) else { return false }
            introPress(core, UInt64(key), false, false)
            return true
        }
        guard flags.isDisjoint(with: [.command, .control]) else { return false }
        switch code {
        case 53:
            if !event.isARepeat { back() }
            return true
        case 48:
            tabbed = walks()
            return !tabbed
        case 36 where !tabbed, 76 where !tabbed:
            if !event.isARepeat { if asking { stems(true) } else if turning { auto(true) } else { next() } }
            return true
        case 36, 49, 76:
            if tabbed { return false }
        default: break
        }
        tabbed = false
        if state.playable {
            if let key = codes[code], !event.isARepeat {
                down[code] = key
                introPress(core, UInt64(key), flags.contains(.shift), true)
                refresh()
            }
        } else if !event.isARepeat {
            switch code {
            case 49: introMove(core, 3, 0); refresh()
            case 124: next()
            case 123: back()
            default: break
            }
        }
        return true
    }
}

final class IntroStage: NSView {
    private let story: IntroStory
    private var link: CADisplayLink?, last = 0.0, monitor: Any?
    private var surface: CAMetalLayer { layer as! CAMetalLayer }

    init(_ story: IntroStory) {
        self.story = story
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        story.wake = { [weak self] in self?.run() }
    }
    required init?(coder: NSCoder) { fatalError() }

    override func makeBackingLayer() -> CALayer {
        let layer = CAMetalLayer()
        (layer.device, layer.pixelFormat, layer.framebufferOnly) = (story.renderer.device, .bgra8Unorm, true)
        layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        layer.isOpaque = false
        return layer
    }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func hitTest(_ point: NSPoint) -> NSView? { story.state.leaving ? nil : super.hitTest(point) }
    override func mouseDown(with event: NSEvent) {}

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        link?.invalidate()
        link = nil
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        NotificationCenter.default.removeObserver(self)
        guard let window else { return }
        link = displayLink(target: self, selector: #selector(tick(_:)))
        link?.add(to: .main, forMode: .common)
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged, .leftMouseDown]) { [weak self] event in
            nonisolated(unsafe) let key = event
            return MainActor.assumeIsolated { self?.hear(key) ?? false } ? nil : event
        }
        for name in [NSWindow.didChangeOcclusionStateNotification, NSWindow.didResignKeyNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(changed(_:)), name: name, object: window)
        }
        run()
    }
    func hear(_ event: NSEvent) -> Bool {
        if AboutGate.shared.holds(event) { return !StudioEscape.pressed(event) && AboutGate.shared.shuts(event) }
        guard let window, event.window === window, window.attachedSheet == nil, !(window.firstResponder is NSTextView) else { return false }
        return story.hear(event)
    }
    @objc private func changed(_ note: Notification) {
        if note.name == NSWindow.didResignKeyNotification { story.lift() }
        run()
    }
    private func run() {
        link?.isPaused = window?.occlusionState.contains(.visible) != true
        last = 0
    }

    override func layout() {
        super.layout()
        let scale = window?.backingScaleFactor ?? 2
        let size = CGSize(width: (bounds.width * scale).rounded(), height: (bounds.height * scale).rounded())
        guard size.width > 0, size.height > 0, surface.drawableSize != size || surface.contentsScale != scale else { return }
        (surface.contentsScale, surface.drawableSize) = (scale, size)
        surface.presentsWithTransaction = true
        paint()
        surface.presentsWithTransaction = false
        run()
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsLayout = true
    }

    @objc private func tick(_ link: CADisplayLink) {
        let now = link.targetTimestamp
        story.advance(last == 0 ? 0 : now - last)
        last = now
        paint()
        if story.state.resting {
            story.advance(0)
            link.isPaused = true
        }
    }
    private func paint() {
        guard bounds.width > 0, let drawable = surface.nextDrawable(), let commands = story.renderer.queue.makeCommandBuffer() else { return }
        story.renderer.draw(story.core, into: drawable.texture, size: bounds.size, scale: surface.contentsScale, commands: commands, curtain: story.state.curtain)
        if surface.presentsWithTransaction {
            commands.commit()
            commands.waitUntilScheduled()
            drawable.present()
        } else {
            commands.present(drawable)
            commands.commit()
        }
    }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
    override func accessibilityLabel() -> String? { story.words }
}

struct IntroView: View {
    @ObservedObject var story: IntroStory
    var offers: AnyView?

    private struct Stage: NSViewRepresentable {
        let story: IntroStory
        func makeNSView(context: Context) -> IntroStage { IntroStage(story) }
        func updateNSView(_ view: IntroStage, context: Context) {}
    }

    var body: some View {
        ZStack { Stage(story: story); IntroControls(story: story, offers: offers) }
            .onAppear { story.pace(NSWorkspace.shared.isVoiceOverEnabled) }
    }
}

struct IntroControls: View {
    @ObservedObject var story: IntroStory
    var offers: AnyView?
    @FocusState private var reached: Bool

    var body: some View {
        GeometryReader { room in
            let look = story.look, middle = room.size.width / 2, row = look.caption + 56 * look.unit + 24, k = max(look.unit, 1)
            Button("Skip") { story.finish() }.buttonStyle(IntroPill(k: k)).modifier(IntroShown(value: look.skip)).position(x: room.size.width - 56 * k, y: 38 * k)
            keys(look, k).position(x: middle, y: row)
            if look.stems > 0 { stems(look, k).position(x: middle, y: row) }
            if look.assist > 0 { IntroAssistRow(story: story, k: k).position(x: middle, y: row) }
            if let retry = story.actions.retry, look.retry > 0 {
                Button("Try again", action: retry).buttonStyle(IntroPill(k: k)).modifier(IntroShown(value: look.retry)).position(x: middle, y: row)
            }
            offer(look, middle)
            if look.start > 0 {
                HStack(spacing: 12 * k) {
                    if story.facts.auto.ask {
                        Button("Turn on automatic analysis") { story.auto(true) }.buttonStyle(IntroPill(strong: true, k: k))
                        Button("Not now") { story.auto(false) }.buttonStyle(IntroPill(k: k))
                    } else {
                        Button("Open library") { story.finish() }.buttonStyle(IntroPill(strong: true, k: k))
                    }
                }.fixedSize().modifier(IntroShown(value: look.start)).position(x: middle, y: row)
            }
            chapters(look)
        }.environment(\.colorScheme, .dark).onChange(of: offers == nil) { if $1 { story.room(0) } }
    }

    private func keys(_ look: IntroLook, _ k: Double) -> some View {
        HStack(spacing: 12 * k) {
            IntroPair(name: "Keys", names: ["ZK SPLIT", "REKORDBOX"], second: story.theirs, k: k) { story.choose(theirs: $0) }.modifier(IntroShown(value: look.keys))
            if look.next > 0, look.stems == 0, look.assist == 0 {
                Button("Continue") { story.next() }.buttonStyle(IntroPill(strong: true, k: k)).modifier(IntroShown(value: look.next))
            }
        }.fixedSize().onHover { story.hold($0, for: \.keys) }
    }
    private func stems(_ look: IntroLook, _ k: Double) -> some View {
        HStack(spacing: 12 * k) {
            if story.facts.stems.ask {
                Button("Turn on stems") { story.stems(true) }.buttonStyle(IntroPill(strong: true, k: k)).focused($reached)
                Button("Not now") { story.stems(false) }.buttonStyle(IntroPill(k: k)).focused($reached)
            } else {
                if story.facts.stems.model != .absent {
                    IntroPair(name: "Stems", names: ["On", "Off"], second: !story.facts.stems.on, k: k) { story.stems(!$0) }.focused($reached)
                }
                if look.next > 0 { Button("Continue") { story.next() }.buttonStyle(IntroPill(strong: true, k: k)) }
            }
        }.fixedSize().modifier(IntroShown(value: look.stems)).onHover { story.hold($0, for: \.stems) }
            .onChange(of: reached) { story.hold($1, for: \.stems) }
    }
    @ViewBuilder private func offer(_ look: IntroLook, _ middle: Double) -> some View {
        if let offers, look.rows.z > 200 {
            offers.padding(.vertical, 14).padding(.horizontal, 2).frame(width: look.rows.z).fixedSize(horizontal: false, vertical: true)
                .background { GeometryReader { area in Color.clear.onAppear { story.room(area.size.height) }.onChange(of: area.size.height) { story.room($1) } } }
                .frame(height: look.rows.w, alignment: .top).clipped()
                .modifier(IntroShown(value: look.list)).position(x: middle, y: look.rows.y + look.rows.w / 2)
        }
    }
    private func chapters(_ look: IntroLook) -> some View {
        ForEach(IntroStory.chapters, id: \.step) { chapter in
            Button { story.go(chapter.step) } label: { Color.clear.frame(width: 30, height: 30).contentShape(Rectangle()) }
                .buttonStyle(.plain).help(chapter.name).accessibilityLabel(chapter.name).disabled(look.whole < 0.5)
                .position(x: look.line.x + look.line.z * introStep(UInt64(chapter.step)) / max(story.state.end, 1), y: look.line.y - 5)
        }
    }
}

struct IntroShown: ViewModifier {
    let value: Double
    func body(content: Content) -> some View { content.opacity(value).disabled(value < 0.5).accessibilityHidden(value < 0.5) }
}

struct IntroPill: ButtonStyle {
    var strong = false
    let k: Double
    private struct Face: View {
        let label: AnyView, pressed: Bool, strong: Bool, k: Double
        @State private var hover = false
        var body: some View {
            let shape = Capsule(style: .circular)
            label.font(.system(size: 13 * k, weight: .medium)).lineLimit(1).fixedSize().padding(.horizontal, 14 * k).frame(height: 34 * k)
                .foregroundStyle(strong ? Color.black : hover ? Theme.ink : Theme.secondary)
                .background(shape.fill(strong ? Theme.ink.opacity(hover ? 0.88 : 1) : hover ? StudioInk.hover : .clear))
                .overlay(shape.strokeBorder(strong ? .clear : StudioInk.edge))
                .opacity(pressed ? 0.7 : 1).contentShape([.interaction, .focusEffect], shape).onHover { hover = $0 }
        }
    }
    func makeBody(configuration: Configuration) -> some View {
        Face(label: AnyView(configuration.label), pressed: configuration.isPressed, strong: strong, k: k)
    }
}

struct IntroPair: View {
    let name: String, names: [String], second: Bool, k: Double
    let choose: (Bool) -> Void
    var body: some View {
        HStack(spacing: 0) {
            ForEach([false, true], id: \.self) { item in
                let title = names[item ? 1 : 0], shape = Capsule(style: .circular)
                Button { choose(item) } label: {
                    Text(title).font(.system(size: 13 * k, weight: .medium)).padding(.horizontal, 14 * k).frame(height: 34 * k)
                        .foregroundStyle(item == second ? Color.black : Theme.secondary).background(shape.fill(item == second ? Theme.ink : .clear))
                        .contentShape([.interaction, .focusEffect], shape)
                }.buttonStyle(.plain).accessibilityLabel(name + " " + title).accessibilityAddTraits(item == second ? .isSelected : [])
            }
        }.overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge).allowsHitTesting(false))
    }
}

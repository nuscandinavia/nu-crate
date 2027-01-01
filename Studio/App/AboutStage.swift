import AppKit
import SwiftUI
import StudioKit

struct AboutRoom {
    var wide = 0.0, high = 0.0, scale = 2.0, ratio = 0.0
    var home = (x: 0.0, y: 0.0, unit: 0.0)
}
struct AboutFrame {
    var dark = 0.0, note = 0.0, shown = 0.0
    var line = (x: 0.0, y: 0.0, wide: 0.0), mark = (x: 0.0, y: 0.0, wide: 0.0, high: 0.0)
    var margin = 0.0
    var count: UInt64 = 0
}

@_silgen_name("nu_about_open") private func aboutOpen() -> OpaquePointer
@_silgen_name("nu_about_close") private func aboutClose(_ about: OpaquePointer)
@_silgen_name("nu_about_turn") private func aboutTurn(_ about: OpaquePointer, _ open: Bool)
@_silgen_name("nu_about_tick") private func aboutTick(_ about: OpaquePointer, _ seconds: Double) -> Bool
@_silgen_name("nu_about_frame") private func aboutFrame(_ about: OpaquePointer, _ room: UnsafePointer<AboutRoom>, _ frame: UnsafeMutablePointer<AboutFrame>) -> UnsafePointer<Double>?

@MainActor final class AboutGate: ObservableObject {
    enum Place { case home, cover, alone }
    static let shared = AboutGate()
    @Published private(set) var on = false
    @Published private(set) var place: Place?
    weak var mark: NSView?
    private(set) weak var stage: AboutStage?
    private(set) var panel: AboutWindow?
    private var watches = [NSObjectProtocol](), settled = false

    var away: Bool { place == .home || place == .cover }
    var hides: Bool { on && NSWorkspace.shared.isVoiceOverEnabled }
    func holds(_ event: NSEvent) -> Bool { on && event.window != nil && event.window === stage?.window }
    func shuts(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown, !event.modifierFlags.contains(.command) else { return false }
        if !event.isARepeat { leave() }
        return true
    }
    func gives(_ event: NSEvent, _ command: String?) -> Bool {
        let home = place == .home
        if event.isARepeat || StudioEscape.pressed(event) || event.modifierFlags.contains(.command) && (!home || command == nil) { return true }
        leave()
        return home && command?.hasPrefix("remove") != true
    }

    func open() {
        guard !on, NSApp.modalWindow == nil else { return }
        on = true
        StudioEscape.first = { AboutGate.shared.leave() }
        if place != nil { stage?.turn(true); return }
        guard let window = mark?.window, window.isVisible, !window.isMiniaturized else { return alone() }
        StudioEscape.clear(window)
        window.makeFirstResponder(nil)
        if window.attachedSheet != nil { return cover(window) }
        if !window.isKeyWindow { window.makeKeyAndOrderFront(nil) }
        place = .home
    }
    @discardableResult func leave() -> Bool {
        guard on else { return false }
        on = false
        if let stage { stage.turn(false) } else { over() }
        return true
    }

    func make() -> AboutStage {
        let made = AboutStage()
        stage = made
        return made
    }
    func shown(_ stage: AboutStage) {
        guard stage === self.stage, let window = stage.window else { return }
        settled = true
        if place == .home { window.disableCursorRects(); NSCursor.arrow.set() }
        let center = NotificationCenter.default
        watches.append(center.addObserver(forName: NSWindow.didResignKeyNotification, object: window, queue: nil) { [weak self] _ in MainActor.assumeIsolated { _ = self?.leave() } })
        watches.append(center.addObserver(forName: NSMenu.didSendActionNotification, object: nil, queue: nil) { [weak self] note in
            let own = (note.userInfo?["MenuItem"] as? NSMenuItem)?.action.map(NSStringFromSelector) == "about:"
            MainActor.assumeIsolated { if !own { self?.leave() } }
        })
        stage.turn(on)
    }
    func over() {
        watches.forEach(NotificationCenter.default.removeObserver)
        watches = []
        if settled, place == .home, let window = stage?.window { window.enableCursorRects(); window.resetCursorRects() }
        if let panel {
            let front = panel.isKeyWindow
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
            self.panel = nil
            if front, let window = mark?.window, window.isVisible { (window.attachedSheet ?? window).makeKey() }
        }
        (stage, place, settled) = (nil, nil, false)
    }

    private func cover(_ window: NSWindow) {
        var top = window
        while let next = top.attachedSheet { top = next }
        let round: CGFloat = if window.styleMask.contains(.fullScreen) { 0 } else if #available(macOS 26, *) { 16 } else { 10 }
        show(.cover, window.frame, round) { top.addChildWindow($0, ordered: .above) }
    }
    private func alone() {
        let near = NSApp.mainWindow.flatMap { $0.isVisible && !$0.isMiniaturized ? $0 : nil } ?? NSApp.windows.first { $0.isVisible && !$0.isMiniaturized && $0.canBecomeMain }
        let area = near?.frame ?? (mark?.window?.screen ?? NSScreen.main)?.visibleFrame ?? .zero, size = NSSize(width: 480, height: 360)
        show(.alone, NSRect(origin: NSPoint(x: (area.midX - size.width / 2).rounded(), y: (area.midY - size.height / 2).rounded()), size: size), 12) { _ in }
    }
    private func show(_ next: Place, _ frame: NSRect, _ round: CGFloat, _ attach: (NSWindow) -> Void) {
        let stage = make(), window = AboutWindow(stage, frame: frame, round: round)
        (place, panel) = (next, window)
        if next == .alone { window.alphaValue = 0 }
        stage.paint()
        attach(window)
        window.makeKeyAndOrderFront(nil)
        shown(stage)
    }
}

class AboutPress: NSView {
    var press: () -> Void = {}, held: (Bool) -> Void = { _ in }
    private var start: NSPoint?
    func carries(_ point: NSPoint) -> Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func mouseDown(with event: NSEvent) {
        start = event.locationInWindow
        held(true)
    }
    override func mouseDragged(with event: NSEvent) {
        guard let start, hypot(event.locationInWindow.x - start.x, event.locationInWindow.y - start.y) > 3, carries(convert(start, from: nil)) else { return }
        self.start = nil
        held(false)
        window?.performDrag(with: event)
    }
    override func mouseUp(with event: NSEvent) {
        guard start != nil else { return }
        start = nil
        held(false)
        if bounds.contains(convert(event.locationInWindow, from: nil)) { press() }
    }
}

final class AboutStage: AboutPress {
    private let core = aboutOpen()
    private let veil = CALayer(), sleeves = CAShapeLayer(), clip = CALayer(), line = CAShapeLayer()
    private let note: NSTextField = {
        let version = Updates.shared.app.version, note = NSTextField(labelWithString: version.isEmpty ? "Development build" : version)
        note.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        note.textColor = NSColor(Theme.tertiary)
        return note
    }()
    private var link: CADisplayLink?, last = 0.0, drawn = 0.0
    private(set) var look = AboutFrame()

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        press = { AboutGate.shared.leave() }
        veil.backgroundColor = .black
        let ink = NSColor(Theme.ink).cgColor
        for shape in [sleeves, line] { shape.fillColor = ink; shape.actions = ["path": NSNull(), "position": NSNull(), "bounds": NSNull(), "contentsScale": NSNull()] }
        clip.masksToBounds = true
        clip.addSublayer(line)
        for one in [veil, sleeves, clip] { layer?.addSublayer(one) }
        addSubview(note)
        note.alphaValue = 0
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit { aboutClose(core) }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { AboutGate.shared.on && frame.contains(point) ? self : nil }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func rightMouseDown(with event: NSEvent) { press() }
    override func scrollWheel(with event: NSEvent) {}
    override func carries(_ point: NSPoint) -> Bool {
        switch AboutGate.shared.place {
        case .home: point.y < 60
        case .alone: true
        default: false
        }
    }

    override func viewWillMove(toWindow next: NSWindow?) {
        if next == nil { lights(0) }
        super.viewWillMove(toWindow: next)
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        link?.invalidate()
        link = nil
        guard window != nil else { return }
        link = displayLink(target: self, selector: #selector(tick(_:)))
        link?.isPaused = true
        link?.add(to: .main, forMode: .common)
        if AboutGate.shared.place == .home { DispatchQueue.main.async { [weak self] in if let self { AboutGate.shared.shown(self) } } }
    }
    override func layout() { super.layout(); paint() }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); needsLayout = true }

    #if STUDIO_PLAYER_TESTS
    static var still = false
    #endif
    func turn(_ open: Bool) {
        aboutTurn(core, open)
        last = 0
        #if STUDIO_PLAYER_TESTS
        if Self.still { return }
        #endif
        if window?.occlusionState.contains(.visible) == true { link?.isPaused = false } else { advance(10) }
    }
    @objc private func tick(_ link: CADisplayLink) {
        let now = link.targetTimestamp
        let step = last == 0 ? link.duration : now - last
        last = now
        advance(step)
    }
    func advance(_ seconds: Double) {
        let moving = aboutTick(core, seconds)
        paint()
        guard !moving else { return }
        link?.isPaused = true
        if !AboutGate.shared.on { AboutGate.shared.over() } else { NSAccessibility.post(element: self, notification: .layoutChanged) }
    }

    private func home() -> (x: Double, y: Double, unit: Double) {
        guard AboutGate.shared.away, IntroGate.shared.story == nil, let mark = AboutGate.shared.mark, let from = mark.window, let window else { return (0, 0, 0) }
        var spot = mark.convert(mark.bounds, to: nil)
        if from !== window { spot = window.convertFromScreen(from.convertToScreen(spot)) }
        spot = convert(spot, from: nil)
        let scale = window.backingScaleFactor, top = ((spot.midY - NuMark.size.height / 2) * scale).rounded() / scale
        return (spot.midX, top + 9.5, 1)
    }
    func paint() {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let scale = window?.backingScaleFactor ?? 2
        var room = AboutRoom(wide: bounds.width, high: bounds.height, scale: scale, ratio: MadeIn.ratio, home: home())
        guard let list = aboutFrame(core, &room, &look) else { return }
        let path = CGMutablePath()
        for n in 0..<Int(look.count) {
            let p = list + n * 7
            switch p[0] {
            case 0: path.move(to: CGPoint(x: p[1], y: p[2]))
            case 1: path.addLine(to: CGPoint(x: p[1], y: p[2]))
            case 2: path.addCurve(to: CGPoint(x: p[5], y: p[6]), control1: CGPoint(x: p[1], y: p[2]), control2: CGPoint(x: p[3], y: p[4]))
            default: path.closeSubpath()
            }
        }
        let alone = AboutGate.shared.place == .alone, cap = look.line.wide / MadeIn.ratio
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for one in [sleeves, line] { one.contentsScale = scale }
        veil.frame = bounds
        veil.opacity = alone ? 1 : Float(look.dark)
        sleeves.path = path
        clip.frame = CGRect(x: look.line.x, y: look.line.y - cap, width: look.shown * look.line.wide * 1.05, height: cap * 3)
        if drawn != look.line.wide {
            drawn = look.line.wide
            line.path = MadeIn().path(in: CGRect(x: 0, y: cap, width: drawn, height: cap)).cgPath
        }
        note.sizeToFit()
        note.setFrameOrigin(NSPoint(x: look.margin - 2, y: bounds.height - look.margin - note.frame.height + 3))
        note.alphaValue = look.note
        if alone { window?.alphaValue = min(1, look.dark * 3) }
        CATransaction.commit()
        lights(look.dark)
    }
    private func lights(_ dark: Double) {
        guard AboutGate.shared.place == .home, let lights = window?.standardWindowButton(.closeButton)?.superview else { return }
        lights.alphaValue = 1 - dark
        lights.isHidden = dark >= 1
    }

    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityRole() -> NSAccessibility.Role? { .group }
    override func accessibilityLabel() -> String? { "About \(Edition.name)" }
    override func accessibilityPerformCancel() -> Bool { AboutGate.shared.leave() }
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? { [NSAccessibilityCustomAction(name: "Close") { AboutGate.shared.leave() }] }
    override func accessibilityChildren() -> [Any]? {
        guard let window, look.shown >= 1 else { return [] }
        let cap = look.line.wide / MadeIn.ratio
        let parts: [(NSAccessibility.Role, String, CGRect)] = [(.image, Edition.name, CGRect(x: look.mark.x, y: look.mark.y, width: look.mark.wide, height: look.mark.high)),
                                                               (.staticText, "Made in Scandinavia", CGRect(x: look.line.x, y: look.line.y, width: look.line.wide, height: cap)),
                                                               (.staticText, note.stringValue, note.frame)]
        return parts.map { role, words, area in
            let one = NSAccessibilityElement()
            one.setAccessibilityParent(self)
            one.setAccessibilityRole(role)
            one.setAccessibilityLabel(words)
            if role == .staticText { one.setAccessibilityValue(words) }
            one.setAccessibilityFrame(window.convertToScreen(convert(area, to: nil)))
            return one
        }
    }
}

struct AboutOver: ViewModifier {
    @ObservedObject private var gate = AboutGate.shared
    private struct Stage: NSViewRepresentable {
        func makeNSView(context: Context) -> AboutStage { AboutGate.shared.make() }
        func updateNSView(_ view: AboutStage, context: Context) {}
    }
    func body(content: Content) -> some View {
        content.overlay { if gate.place == .home { Stage() } }
    }
}

struct AboutMark: View {
    @ObservedObject private var gate = AboutGate.shared
    @State private var hover = false
    @State private var held = false

    private struct Press: NSViewRepresentable {
        @Binding var held: Bool
        func makeNSView(context: Context) -> AboutPress {
            let view = AboutPress()
            view.press = { if !AboutGate.shared.leave() { AboutGate.shared.open() } }
            view.held = { held = $0 }
            AboutGate.shared.mark = view
            return view
        }
        func updateNSView(_ view: AboutPress, context: Context) {}
    }

    var body: some View {
        NuMark().fill(held ? Theme.secondary : Theme.ink).opacity(gate.away ? 0 : 1).frame(width: NuMark.size.width, height: NuMark.size.height)
            .background { RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Color(white: 22 / 255)).opacity(hover && !gate.away ? 1 : 0).frame(width: 53.5, height: 34) }
            .overlay { Press(held: $held).frame(width: 53.5, height: 34).onHover { hover = $0 } }
            .help(gate.on ? "" : "About \(Edition.name)")
            .accessibilityElement().accessibilityLabel("About \(Edition.name)").accessibilityAddTraits(.isButton).accessibilityAction { gate.open() }
    }
}

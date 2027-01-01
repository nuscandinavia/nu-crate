import AppKit
import SwiftUI
import StudioKit

@inline(never) func cpu() -> UInt64 { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) }

@MainActor final class Rig {
    let window: NSWindow
    let root: NSView
    init(_ view: some View, _ size: NSSize) {
        Region.settle()
        let host = NSHostingView(rootView: view)
        host.safeAreaRegions = []
        root = host
        window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = root
        window.setContentSize(size)
        Rig.awake
    }
    static let awake: Void = {
        held = ProcessInfo.processInfo.beginActivity(options: [.userInitiatedAllowingIdleSystemSleep, .latencyCritical], reason: "checks")
    }()
    private static var held: NSObjectProtocol?
    func settle(_ quiet: Int = 3) {
        var idle = 0
        var guardrail = 0
        let end = CACurrentMediaTime() + 4
        while idle < quiet && guardrail < 4000 && CACurrentMediaTime() < end {
            let c = cpu()
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001))
            root.layoutSubtreeIfNeeded()
            CATransaction.flush()
            idle = cpu() - c < 60_000 ? idle + 1 : 0
            guardrail += 1
        }
    }
    func cost(_ s: inout Stat, _ body: () -> Void) {
        let c = cpu()
        body()
        settle()
        s.add(cpu() - c)
    }
    func scrollers() -> [NSScrollView] {
        var out = [NSScrollView]()
        func walk(_ v: NSView) { if let s = v as? NSScrollView { out.append(s) }; v.subviews.forEach(walk) }
        walk(root)
        return out
    }
    var table: NSScrollView? {
        scrollers().filter { ($0.documentView?.frame.height ?? 0) > $0.contentView.bounds.height + 1 }.max { ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0) }
    }
}

@MainActor func act(_ element: NSObject?, _ name: String) -> Bool {
    let s = NSSelectorFromString("accessibilityCustomActions")
    guard let element, element.responds(to: s), let all = element.perform(s)?.takeUnretainedValue() as? [NSAccessibilityCustomAction], let one = all.first(where: { $0.name == name }) else { return false }
    if let handler = one.handler { return handler() }
    guard let target = one.target, let selector = one.selector else { return false }
    _ = target.perform(selector, with: one)
    return true
}
@MainActor func seek(_ label: String, in root: NSObject) -> NSObject? {
    func walk(_ e: Any, _ depth: Int) -> NSObject? {
        guard depth < 80, let o = e as? NSObject else { return nil }
        let s = NSSelectorFromString("accessibilityLabel"), kids = NSSelectorFromString("accessibilityChildren")
        if o.responds(to: s), o.perform(s)?.takeUnretainedValue() as? String == label { return o }
        guard o.responds(to: kids), let list = o.perform(kids)?.takeUnretainedValue() as? [Any] else { return nil }
        for c in list { if let hit = walk(c, depth + 1) { return hit } }
        return nil
    }
    return walk(root, 0)
}

@MainActor func says(_ words: String, in root: NSObject) -> Bool {
    func walk(_ e: Any, _ depth: Int) -> Bool {
        guard depth < 80, let o = e as? NSObject else { return false }
        for name in ["accessibilityLabel", "accessibilityValue"] {
            let s = NSSelectorFromString(name)
            if o.responds(to: s), let text = o.perform(s)?.takeUnretainedValue() as? String, text.contains(words) || text.contains(words.capitals) { return true }
        }
        let kids = NSSelectorFromString("accessibilityChildren")
        guard o.responds(to: kids), let list = o.perform(kids)?.takeUnretainedValue() as? [Any] else { return false }
        return list.contains { walk($0, depth + 1) }
    }
    return walk(root, 0)
}

@MainActor final class Stand {
    let rig: Rig
    var failed = 0
    init(_ view: some View, _ size: NSSize) {
        Region.settle()
        rig = Rig(view, size)
        rig.window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        _ = NSApplication.shared.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        pump(0.4)
    }
    func pump(_ t: Double, every wait: Double = 0.004) {
        let end = Date().addingTimeInterval(t)
        while Date() < end {
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: wait))
            rig.root.layoutSubtreeIfNeeded()
            CATransaction.flush()
        }
    }
    func find(_ label: String, last: Bool = false) -> NSObject? { seek(label, last, false) ?? seek(label, last, true) }
    private func seek(_ label: String, _ last: Bool, _ loose: Bool) -> NSObject? {
        var hit: NSObject?
        let wanted = loose ? label.lowercased() : label
        func text(_ o: NSObject, _ name: String) -> String? {
            let s = NSSelectorFromString(name)
            let said = o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() as? String : nil
            return loose ? said?.lowercased() : said
        }
        func walk(_ e: Any, _ depth: Int) {
            guard last || hit == nil, depth < 80, let o = e as? NSObject else { return }
            if text(o, "accessibilityLabel") == wanted || text(o, "accessibilityTitle") == wanted { hit = o; if !last { return } }
            let s = NSSelectorFromString("accessibilityChildren")
            guard o.responds(to: s), let list = o.perform(s)?.takeUnretainedValue() as? [Any] else { return }
            for c in list { walk(c, depth + 1) }
        }
        walk(rig.root, 0)
        return hit
    }
    func cut() -> [String] {
        guard let page = rig.scrollers().last else { return ["no page"] }
        let clip = page.contentView, edge = rig.window.convertToScreen(clip.convert(clip.bounds, to: nil)).minY
        var hits = [String]()
        func walk(_ e: Any, _ depth: Int) {
            guard depth < 80, let o = e as? NSObject else { return }
            let kids = NSSelectorFromString("accessibilityChildren"), box = NSSelectorFromString("accessibilityFrame")
            let list = o.responds(to: kids) ? o.perform(kids)?.takeUnretainedValue() as? [Any] ?? [] : []
            if list.isEmpty, o.responds(to: box) {
                typealias Frame = @convention(c) (NSObject, Selector) -> NSRect
                let at = unsafeBitCast(o.method(for: box), to: Frame.self)(o, box)
                if at.minY < edge - 1, at.maxY > edge + 1, at.height < 300 {
                    let name = NSSelectorFromString("accessibilityLabel"), value = NSSelectorFromString("accessibilityValue")
                    let said = [name, value].compactMap { o.responds(to: $0) ? o.perform($0)?.takeUnretainedValue() as? String : nil }.first { !$0.isEmpty }
                    hits.append("\(said ?? o.className) \(Int(at.maxY - edge)) of \(Int(at.height))")
                }
            }
            for c in list { walk(c, depth + 1) }
        }
        walk(clip, 0)
        return hits
    }
    func value(_ label: String) -> String? {
        guard let hit = find(label) else { return nil }
        return hit.perform(NSSelectorFromString("accessibilityValue"))?.takeUnretainedValue() as? String
    }
    @discardableResult func press(_ label: String, wait: Double = 0.25) -> Bool {
        guard let hit = find(label) else { expect("find \(label)", false); return false }
        typealias Press = @convention(c) (NSObject, Selector) -> Bool
        let s = NSSelectorFromString("accessibilityPerformPress")
        let done = unsafeBitCast(hit.method(for: s), to: Press.self)(hit, s)
        pump(wait)
        return done
    }
    func open(_ page: SettingsPage, wait: Double = 0.25) {
        let section = SettingsSection(page), parts = section.pages.count > 1
        press(section.rawValue, wait: parts ? 0.05 : wait)
        if parts { press(section.rawValue + " " + page.rawValue, wait: wait) }
    }
    func scroll(_ y: CGFloat) {
        guard let page = rig.scrollers().last else { return }
        page.contentView.scroll(to: NSPoint(x: 0, y: min(y, max(0, (page.documentView?.frame.height ?? 0) - page.contentView.bounds.height))))
        page.reflectScrolledClipView(page.contentView)
        pump(0.1)
    }
    var scene: ProfileCanvas? {
        func walk(_ v: NSView) -> ProfileCanvas? { v as? ProfileCanvas ?? v.subviews.lazy.compactMap(walk).first }
        return walk(rig.root)
    }
    func moment(_ out: String, _ name: String) {
        guard let scene, let now = scene.layer?.presentation() else { return expect("a picture of \(name)", false) }
        let size = scene.bounds.size, g = CGContext(data: nil, width: Int(size.width) * 2, height: Int(size.height) * 2, bitsPerComponent: 8, bytesPerRow: 0,
                                                    space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        g.fill(CGRect(x: 0, y: 0, width: size.width * 2, height: size.height * 2))
        g.translateBy(x: 0, y: size.height * 2)
        g.scaleBy(x: 2, y: -2)
        now.render(in: g)
        try! NSBitmapImageRep(cgImage: g.makeImage()!).representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
    }
    func shot(_ out: String, _ name: String, scale: Int = 2) {
        let size = rig.root.bounds.size
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        rep.size = size
        rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        print("wrote", name, Int(size.width), Int(size.height), "at \(scale)x")
    }
    func expect(_ name: String, _ pass: Bool, _ note: @autoclosure () -> String = "") {
        if !pass { failed += 1 }
        print(pass ? "ok  " : "FAIL", name, note())
    }
}

import AppKit
import StudioKit
import SwiftUI

struct SleeveMark: Shape {
    private static let sleeves: [[CGFloat]] = [[-294, 101, 173], [-134, 208, 280], [26, 104, 176], [186, 124, 196]]
    static let ratio: CGFloat = 588 / 560

    func path(in rect: CGRect) -> Path {
        let unit = rect.height / 560
        return Path { path in
            for sleeve in Self.sleeves {
                let left = rect.midX + sleeve[0] * unit, right = left + 108 * unit
                path.addLines([CGPoint(x: left, y: rect.midY - sleeve[1] * unit), CGPoint(x: right, y: rect.midY - sleeve[2] * unit),
                               CGPoint(x: right, y: rect.midY + sleeve[2] * unit), CGPoint(x: left, y: rect.midY + sleeve[1] * unit)])
                path.closeSubpath()
            }
        }
    }
}

struct MadeIn: Shape {
    static let words = "MADE IN SCANDINAVIA."
    private static let line: (path: CGPath, width: CGFloat, height: CGFloat) = {
        let font = Theme.brandNSFont(58), text = NSAttributedString(string: words, attributes: [.font: font, .kern: -0.4]), whole = CGMutablePath()
        var ink = CGRect.zero
        for run in CTLineGetGlyphRuns(CTLineCreateWithAttributedString(text)) as! [CTRun] {
            let count = CTRunGetGlyphCount(run), face = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as! CTFont
            var glyphs = [CGGlyph](repeating: 0, count: count), places = [CGPoint](repeating: .zero, count: count)
            CTRunGetGlyphs(run, CFRange(), &glyphs)
            CTRunGetPositions(run, CFRange(), &places)
            for (glyph, place) in zip(glyphs, places) {
                guard let shape = CTFontCreatePathForGlyph(face, glyph, nil) else { continue }
                if !whole.isEmpty { ink = whole.boundingBoxOfPath }
                whole.addPath(shape, transform: CGAffineTransform(translationX: place.x, y: place.y))
            }
        }
        var flip = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: -ink.minX, ty: font.capHeight)
        return (whole.copy(using: &flip) ?? whole, ink.width, font.capHeight)
    }()
    static let ratio = line.width / line.height

    func path(in rect: CGRect) -> Path {
        Path(Self.line.path).applying(CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / Self.line.width, y: rect.width / Self.line.width))
    }
}

struct AboutSign: View {
    static let column: CGFloat = 157
    let version, build: String
    var small = false

    var body: some View {
        let wide = small ? 116 : Self.column
        VStack(spacing: small ? 21 : 32) {
            SleeveMark().fill(Theme.ink).frame(width: wide, height: wide / SleeveMark.ratio)
                .accessibilityElement().accessibilityLabel(Edition.name).accessibilityAddTraits(.isImage)
            MadeIn().fill(Theme.ink).frame(width: Self.column, height: Self.column / MadeIn.ratio)
                .accessibilityElement().accessibilityLabel("Made in Scandinavia").accessibilityAddTraits(.isStaticText)
        }.frame(maxWidth: .infinity, maxHeight: .infinity).overlay(alignment: .bottomLeading) {
            Text(version.isEmpty ? "Development build" : version).font(.system(size: 12)).monospacedDigit().foregroundStyle(Theme.tertiary)
                .help(build.isEmpty ? "" : "Build \(Region.spaced(build))")
        }
    }
}

struct AboutRow<Content: View>: View {
    let title: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Rule().padding(.vertical, 22)
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                Text(title).font(Theme.brand(16)).accessibilityAddTraits(.isHeader).frame(width: AboutSign.column + 3, alignment: .leading)
                VStack(alignment: .leading, spacing: 10, content: content).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

final class AboutWindow: NSWindow {
    init(_ stage: AboutStage, frame: NSRect, round: CGFloat) {
        super.init(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
        title = "About \(Edition.name)"
        backgroundColor = .clear
        isOpaque = false
        hasShadow = false
        appearance = NSAppearance(named: .darkAqua)
        isReleasedWhenClosed = false
        animationBehavior = .none
        collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        contentView = stage
        stage.layer?.cornerRadius = round
        stage.layer?.cornerCurve = .continuous
        stage.layer?.masksToBounds = round > 0
    }
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
    override func performClose(_ sender: Any?) { AboutGate.shared.leave() }
    override func validateMenuItem(_ item: NSMenuItem) -> Bool { item.action == #selector(performClose(_:)) || super.validateMenuItem(item) }
    override func keyDown(with event: NSEvent) { _ = AboutGate.shared.shuts(event) }
}

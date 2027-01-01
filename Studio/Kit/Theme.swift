import AppKit
import CoreText
import SwiftUI

public enum Theme {
    public static let paper = Color.black
    public static let ink = Color(white: 0.96)
    public static let secondary = Color(white: 0.75)
    public static let tertiary = Color(white: 0.59)
    public static let faint = ink.opacity(0.19)
    public static let hairline = ink.opacity(0.095)
    public static let fill = ink.opacity(0.068)
    public static let hover = ink.opacity(0.055)
    static let selectionStroke = ink.opacity(0.46)

    static let caption = text(12.5)
    static let body = text(13.5)
    static let label = text(13.5, .medium)
    static let section = brand(16)
    static let itemTitle = text(14, .medium)
    static let metadata = text(11.5, .medium).monospacedDigit()
    static let tag = text(12, .medium)
    static let count = caption.monospacedDigit()
    static let controlHeight: CGFloat = 34
    static let controlShape = Capsule(style: .circular)
    static let cardShape = RoundedRectangle(cornerRadius: 10, style: .continuous)
    public static let good = Color(red: 0x31 / 255, green: 0xc5 / 255, blue: 0x59 / 255)
    public static let warning = Color(red: 0xfb / 255, green: 0xb3 / 255, blue: 0x15 / 255)
    public static let critical = Color(red: 0xdc / 255, green: 0x3c / 255, blue: 0x3d / 255)

    static let brandName = "MontserratThin-Medium"
    nonisolated(unsafe) static var brandReady = false

    public static func registerFonts(_ candidates: [URL] = []) {
        var urls = candidates
        if let bundled = Bundle.main.url(forResource: "NUS", withExtension: "woff2") {
            urls.insert(bundled, at: 0)
        }
        urls.append(URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent("Resources/NUS.woff2"))
        for url in urls where FileManager.default.fileExists(atPath: url.path) {
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            if NSFont(name: brandName, size: 12) != nil {
                brandReady = true
                return
            }
        }
    }

    public static func brand(_ size: CGFloat) -> Font {
        brandReady ? .custom(brandName, fixedSize: size) : .system(size: size, weight: .semibold)
    }

    public static func brandNSFont(_ size: CGFloat) -> NSFont {
        NSFont(name: brandName, size: size) ?? .systemFont(ofSize: size, weight: .semibold)
    }

    public static func text(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight)
    }

    public static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }
}

// A containing sheet yields its cancel shortcut while an inner view handles Escape.
public struct CrateHandlesEscapeKey: PreferenceKey {
    public static let defaultValue = false
    public static func reduce(value: inout Bool, nextValue: () -> Bool) {
        value = value || nextValue()
    }
}

extension View {
    func cratePopover<Content: View>(
        isPresented: Binding<Bool>, @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        // Report from the presenter. The popover has its own responder chain.
        popover(isPresented: isPresented) {
            content().onExitCommand { isPresented.wrappedValue = false }
        }
        .preference(key: CrateHandlesEscapeKey.self, value: isPresented.wrappedValue)
    }
}

struct Hairline: View {
    var vertical = false

    var body: some View {
        Rectangle()
            .fill(Theme.hairline)
            .frame(width: vertical ? 1 : nil, height: vertical ? nil : 1)
    }
}

struct Meter: View {
    let value: Double
    var tint: Color = Theme.ink
    var height: CGFloat = 5

    var body: some View {
        GeometryReader { geometry in
            let clamped = min(max(value, 0), 1)
            let gap: CGFloat = clamped > 0 && clamped < 1 ? 2 : 0
            HStack(spacing: gap) {
                if clamped > 0 {
                    Capsule().fill(tint).frame(width: max(height, (geometry.size.width - gap) * clamped))
                }
                if clamped < 1 {
                    Capsule().fill(Theme.faint)
                }
            }
        }
        .frame(height: height)
        .accessibilityElement()
        .accessibilityValue(Text("\(Int((value * 100).rounded())) percent"))
    }
}

struct Spinner: View {
    var size: CGFloat = 12

    var body: some View {
        TimelineView(.animation) { context in
            let turn = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 0.9) / 0.9
            ZStack {
                Circle().stroke(Theme.faint, lineWidth: 1.5)
                Circle()
                    .trim(from: 0, to: 0.28)
                    .stroke(Theme.ink, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                    .rotationEffect(.degrees(turn * 360))
            }
            .frame(width: size, height: size)
        }
    }
}

struct Pulse: View {
    let color: Color

    var body: some View {
        TimelineView(.animation) { context in
            let phase = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.6) / 1.6
            ZStack {
                Circle().fill(color.opacity(0.35 * (1 - phase))).frame(width: 7 + 9 * phase, height: 7 + 9 * phase)
                Circle().fill(color).frame(width: 7, height: 7)
            }
            .frame(width: 16, height: 16)
        }
    }
}

struct QuietButtonStyle: ButtonStyle {
    var prominent = false
    var iconOnly = false

    func makeBody(configuration: Configuration) -> some View {
        QuietButtonBody(configuration: configuration, prominent: prominent, iconOnly: iconOnly)
    }

    private struct QuietButtonBody: View {
        let configuration: Configuration
        let prominent: Bool
        let iconOnly: Bool
        @State private var hovering = false
        @Environment(\.isEnabled) private var enabled

        var body: some View {
            let active = hovering && enabled
            let shape = Theme.controlShape
            configuration.label
                .font(Theme.label)
                .lineLimit(1)
                .foregroundStyle(prominent ? Color.black : Theme.ink)
                .padding(.horizontal, iconOnly ? 0 : (prominent ? 16 : 13))
                .frame(width: iconOnly ? Theme.controlHeight : nil, height: Theme.controlHeight)
                .background(shape.fill(prominent ? Theme.ink.opacity(active ? 0.88 : 1) : Theme.paper))
                .overlay(shape.strokeBorder(prominent ? Color.clear : (active ? Theme.secondary : Theme.faint)))
                .contentShape(shape)
                .opacity(enabled ? (configuration.isPressed ? 0.68 : 1) : 0.4)
                .onHover { hovering = $0 }
                .animation(.easeOut(duration: 0.08), value: active)
        }
    }
}

struct RefreshGlyph: View {
    var body: some View {
        Image(systemName: "arrow.clockwise")
            .font(.system(size: 14, weight: .medium))
    }
}

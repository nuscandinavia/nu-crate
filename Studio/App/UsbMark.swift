import SwiftUI

struct UsbMark: View {
    var height = 18.0
    private struct Trident: Shape {
        private static let mark: CGPath = {
            let lines = CGMutablePath()
            lines.addLines(between: [CGPoint(x: 7, y: 3), CGPoint(x: 7, y: 15.5)])
            lines.addLines(between: [CGPoint(x: 11.5, y: 6.5), CGPoint(x: 11.5, y: 8.7), CGPoint(x: 7, y: 11.4)])
            lines.addLines(between: [CGPoint(x: 2.5, y: 8), CGPoint(x: 2.5, y: 10.5), CGPoint(x: 7, y: 13.2)])
            let tip = CGMutablePath()
            tip.addLines(between: [CGPoint(x: 7, y: 0.7), CGPoint(x: 8.8, y: 3.7), CGPoint(x: 5.2, y: 3.7)])
            tip.closeSubpath()
            return [
                tip, tip.copy(strokingWithWidth: 0.6, lineCap: .round, lineJoin: .round, miterLimit: 4),
                CGPath(roundedRect: CGRect(x: 10, y: 4.6, width: 3, height: 3), cornerWidth: 0.5, cornerHeight: 0.5, transform: nil),
                CGPath(ellipseIn: CGRect(x: 0.9, y: 5.9, width: 3.2, height: 3.2), transform: nil),
                CGPath(ellipseIn: CGRect(x: 5, y: 13.9, width: 4, height: 4), transform: nil),
            ].reduce(lines.copy(strokingWithWidth: 1.4, lineCap: .round, lineJoin: .round, miterLimit: 4)) { $0.union($1) }
        }()
        func path(in rect: CGRect) -> Path {
            let u = rect.height / 18
            return Path(Self.mark).applying(CGAffineTransform(translationX: rect.midX - 7 * u, y: rect.minY).scaledBy(x: u, y: u))
        }
    }
    var body: some View {
        Trident().fill().frame(width: height * 14 / 18, height: height).accessibilityHidden(true)
    }
}

import AppKit
import SwiftUI

struct CodexMark: Shape {
    static let small: CGFloat = 24
    private static let plain = cut(0.151), strong = cut(0.182)

    static func outline(_ side: CGFloat) -> CGPath { side < small ? strong : plain }

    nonisolated func path(in rect: CGRect) -> Path {
        let side = min(rect.width, rect.height)
        return Path(Self.outline(side)).applying(CGAffineTransform(translationX: rect.midX, y: rect.midY).scaledBy(x: side / 2, y: side / 2))
    }

    static func image(_ side: CGFloat) -> NSImage {
        NSImage(size: NSSize(width: side, height: side), flipped: true) { box in
            guard let pen = NSGraphicsContext.current?.cgContext else { return false }
            pen.addPath(CodexMark().path(in: box).cgPath)
            pen.fillPath()
            return true
        }
    }

    private static func cut(_ thick: CGFloat) -> CGPath {
        let grow: CGFloat = 1 / 0.984, far = 0.5037 * grow, wide = 0.4963 * grow, unit = grow / 152
        func disc(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat) -> CGPath { CGPath(ellipseIn: CGRect(x: x - r, y: y - r, width: 2 * r, height: 2 * r), transform: nil) }
        let body = (0..<6).reduce(disc(0, 0, far)) { path, n in
            let angle = (14.9 + 60 * CGFloat(n)) * .pi / 180
            return path.union(disc(far * cos(angle), far * sin(angle), wide), using: .winding)
        }
        let strokes: [(CGPoint, CGPoint)] = [(CGPoint(x: -68, y: -42), CGPoint(x: -45, y: 1)), (CGPoint(x: -45, y: 1), CGPoint(x: -68, y: 43)), (CGPoint(x: 10, y: 42), CGPoint(x: 68, y: 42))]
        return strokes.reduce(body) { path, ends in
            let line = CGMutablePath()
            line.move(to: CGPoint(x: ends.0.x * unit, y: ends.0.y * unit))
            line.addLine(to: CGPoint(x: ends.1.x * unit, y: ends.1.y * unit))
            return path.subtracting(line.copy(strokingWithWidth: thick, lineCap: .round, lineJoin: .round, miterLimit: 1), using: .winding)
        }
    }
}

import Foundation

enum WaveWords {
    static func label(_ deck: Int, overview: Bool) -> String { "Deck \(deck) \(overview ? "overview" : "detailed") waveform" }
    static func help(overview: Bool) -> String {
        overview ? "Click or drag to seek" : "Drag or scroll horizontally to seek, pinch or scroll vertically to zoom"
    }
    static func time(_ seconds: Int) -> String {
        func count(_ n: Int, _ unit: String) -> String { "\(n) \(unit)\(n == 1 ? "" : "s")" }
        let hours = seconds / 3600, minutes = seconds / 60 % 60
        return ((hours > 0 ? [count(hours, "hour")] : []) + (seconds >= 60 ? [count(minutes, "minute")] : []) + [count(seconds % 60, "second")]).joined(separator: " ")
    }
    static func place(_ position: Double, of duration: Double) -> String {
        guard position.isFinite, duration.isFinite, duration > 0 else { return "" }
        let whole = Int(duration), at = min(whole, max(0, Int(position)))
        return "\(time(at)), \(time(whole - at)) remaining"
    }
}

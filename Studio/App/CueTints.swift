import Foundation

private let slots = Array("ABCDEFGH").map(String.init)

extension Song {
    var tints: [StudioGrid.Cue] {
        (rawCues ?? []).compactMap { point in
            let at = Double(point.time_ms) / 1000
            if point.kind == 0 {
                let code = UInt8(clamping: point.color_id)
                return [1, 7].contains(code) ? nil : StudioGrid.Cue(slot: "M", at: at, pink: false, rgb: CueSwatch.rgb(true, Int(code)))
            }
            guard (1...9).contains(point.kind), point.kind != 4 else { return nil }
            let code = UInt8(clamping: point.color_code)
            let slot = slots[point.kind - (point.kind > 4 ? 2 : 1)]
            return [1, 45].contains(code) ? nil : StudioGrid.Cue(slot: slot, at: at, pink: false, rgb: CueSwatch.rgb(false, Int(code)))
        }
    }
}

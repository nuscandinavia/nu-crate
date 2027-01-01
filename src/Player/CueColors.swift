import SwiftUI

@_silgen_name("nu_studio_cue_color") private func cueColor(_ memory: Bool, _ index: UInt8) -> UInt32
@_silgen_name("nu_studio_cue_palette") private func cuePalette(_ memory: Bool, _ out: UnsafeMutablePointer<UInt32>, _ room: Int) -> Int
@_silgen_name("nu_studio_cue_name") private func cueName(_ memory: Bool, _ code: UInt8) -> UnsafePointer<CChar>?
@_silgen_name("nu_studio_cue_under") private func cueUnder(_ memory: UnsafePointer<Double>, _ count: Int, _ at: Double) -> Int
@_silgen_name("nu_studio_cue_match") private func cueMatch(_ memory: UInt8) -> UInt8
@_silgen_name("nu_studio_cue_voiced") private func cueVoiced(_ spans: UnsafePointer<Double>, _ count: Int, _ from: Double, _ to: Double) -> Bool
@_silgen_name("nu_studio_cue_carry")
private func cueCarry(_ input: UnsafePointer<UInt8>, _ count: Int, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int

struct CueSwatch: Identifiable {
    let id: Int
    let rgb: UInt32
    let name: String

    static let hot = list(false), memory = list(true)
    static func rgb(_ memory: Bool, _ code: Int) -> UInt32 { cueColor(memory, UInt8(clamping: code)) }
    private static func list(_ memory: Bool) -> [CueSwatch] {
        var words = [UInt32](repeating: 0, count: 64)
        let count = cuePalette(memory, &words, words.count)
        return words.prefix(count).map { word in
            CueSwatch(id: Int(word >> 24), rgb: word & 0xffffff, name: cueName(memory, UInt8(word >> 24)).map { String(cString: $0) } ?? "")
        }
    }
}

struct CueColors: Codable, Hashable {
    struct Mark: Codable, Hashable { let at: Double, color: Int }
    var hot = [String: Int](), memory = [Mark]()
    var saved: CueColors? { hot.isEmpty && memory.isEmpty ? nil : self }

    func memory(_ at: Double) -> Int? { memory.first { abs($0.at - at) < 0.0005 }?.color }
    mutating func setMemory(_ at: Double, _ color: Int?) {
        memory.removeAll { abs($0.at - at) < 0.0005 }
        if let color { memory.append(Mark(at: at, color: color)) }
        memory.sort { $0.at < $1.at }
    }

    static func voiced(_ spans: [[Double]], _ from: Double, _ to: Double) -> Bool {
        let flat = spans.filter { $0.count == 2 }.flatMap { $0 }
        return cueVoiced(flat, flat.count / 2, from, to)
    }

    static func under(_ memory: [Double], _ at: Double) -> Double? {
        let i = cueUnder(memory, memory.count, at)
        return i < 0 ? nil : memory[i]
    }
    static func match(_ memory: Int?) -> Int? {
        let code = Int(cueMatch(UInt8(clamping: memory ?? 0)))
        return code == 0 ? nil : code
    }

    func carried(from before: CuePlan, to after: CuePlan, source: String? = nil, target: String? = nil, placed: Bool = false) -> CueColors {
        guard saved != nil else { return self }
        struct Side: Encodable {
            let bpm, first: Double, hot: [String: Double], memory: [Double]
            init(_ plan: CuePlan) { (bpm, first, hot, memory) = (plan.bpm, plan.first, plan.hot, plan.memory) }
        }
        struct Request: Encodable { let before, after: Side, picks: CueColors, source, target: String?, placed: Bool }
        struct Kept: Decodable { let hot: [String: Int], memory: [[Int]] }
        var result = [UInt8](repeating: 0, count: 4096)
        guard let input = try? JSONEncoder().encode(Request(before: Side(before), after: Side(after), picks: self, source: source, target: target, placed: placed)) else { return self }
        let length = input.withUnsafeBytes { cueCarry($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &result, result.count) }
        guard length > 0, let kept = try? JSONDecoder().decode(Kept.self, from: Data(result.prefix(length))) else { return CueColors() }
        return CueColors(hot: kept.hot, memory: kept.memory.map { Mark(at: after.memory[$0[0]], color: $0[1]) }.sorted { $0.at < $1.at })
    }
}

struct CueSwatches: View {
    let list: [CueSwatch]
    let shown: UInt32?
    let columns: Int
    let pick: (Int) -> Void

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: columns), spacing: 4) {
            ForEach(list) { swatch in
                Button { if shown != swatch.rgb { pick(swatch.id) } } label: {
                    ZStack {
                        if swatch.id == 0 {
                            Image(systemName: "nosign").font(.system(size: 15)).foregroundStyle(StudioInk.second)
                        } else {
                            Circle().fill(Color(cgColor: DeckPaint.color(swatch.rgb))).frame(width: 16, height: 16)
                        }
                        Circle().strokeBorder(shown == swatch.rgb ? StudioInk.ink : .clear, lineWidth: 1.5).frame(width: 24, height: 24)
                    }
                    .frame(maxWidth: .infinity, minHeight: 28).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(swatch.name).accessibilityLabel(swatch.name + (swatch.id == 0 ? "" : " cue color"))
                .accessibilityAddTraits(shown == swatch.rgb ? .isSelected : [])
            }
        }
    }
}

import CoreGraphics
import Foundation
import IOSurface

@MainActor final class StemShader {
    struct Scene: @unchecked Sendable {
        let bands: WaveBands
        let axis: WaveAxis
        let height, pixels: Double
        let grid: StudioGrid
        let overview: Bool
        let shape: WaveShape
        let traces: [CGPath]
        let ghosts: Bool
        let duration: Double
        let look: StemLook?
        let tones: [WaveTone]

        func surface() -> IOSurface? {
            DeckPaint.surface(bands:bands, axis:axis, height:height, pixels:pixels, version:grid, overview:overview, shape:shape,
                              traces:traces, ghosts:ghosts, duration:duration, stems:look, tones:tones)
        }
    }
    private struct Painted: @unchecked Sendable { let surface: IOSurface? }

    private let queue = DispatchQueue(label:"nu.studio.stems.shade", qos:.userInteractive)
    private var busy = false, late = false
    private(set) static var painted = 0

    func paint(_ scene: Scene, again: @escaping () -> Void, done: @escaping (IOSurface) -> Void) {
        guard !busy else { late = true; return }
        busy = true
        queue.async {
            let result = Painted(surface:autoreleasepool { scene.surface() })
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                busy = false
                Self.painted += 1
                let missed = late
                late = false
                if let surface = result.surface { done(surface) }
                if missed, !busy { again() }
            }
        }
    }
}

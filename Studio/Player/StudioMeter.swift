import AVFoundation
import AudioToolbox

@_silgen_name("nu_meter_new")
private func newMeter(_ sampleRate: Double) -> UnsafeMutableRawPointer
@_silgen_name("nu_meter_release")
private func releaseMeter(_ context: UnsafeMutableRawPointer)
@_silgen_name("nu_meter_enable")
private func enableMeter(_ context: UnsafeMutableRawPointer, _ enabled: Bool)
@_silgen_name("nu_meter_render")
private func renderMeter(_ context: UnsafeMutableRawPointer, _ left: UnsafePointer<Float>?,
                         _ right: UnsafePointer<Float>?, _ frames: UInt32)
@_silgen_name("nu_meter_read")
private func readMeter(_ context: UnsafeMutableRawPointer, _ right: Bool,
                       _ level: UnsafeMutablePointer<Float>, _ peak: UnsafeMutablePointer<Float>) -> Bool

private struct Strip {
    let core: StudioCore
    let slot: UInt32
    let meter: UnsafeMutableRawPointer
}

// A noncapturing AudioUnit callback. The EQ already renders planar Float32
// audio. Borrow it here without installing a second buffered audio pipeline.
private func finishStrip(_ context: UnsafeMutableRawPointer, _ flags: UnsafeMutablePointer<AudioUnitRenderActionFlags>,
                         _ time: UnsafePointer<AudioTimeStamp>, _ bus: UInt32, _ frames: UInt32,
                         _ data: UnsafeMutablePointer<AudioBufferList>?) -> OSStatus {
    let action = flags.pointee
    guard action.contains(.unitRenderAction_PostRender), bus == 0 else { return 0 }
    let strip = context.assumingMemoryBound(to:Strip.self).pointee
    guard !action.contains(.unitRenderAction_OutputIsSilence),
          !action.contains(.unitRenderAction_PostRenderError), let data, data.pointee.mNumberBuffers == 2 else {
        renderMeter(strip.meter, nil, nil, frames)
        return 0
    }
    // AudioBufferList has a variable-length trailing C array. Borrow the
    // elements directly to avoid Swift collection metadata on this thread.
    withUnsafePointer(to:&data.pointee.mBuffers) { buffers in
        guard let left = buffers[0].mData?.assumingMemoryBound(to:Float.self),
              let right = buffers[1].mData?.assumingMemoryBound(to:Float.self) else { return }
        rackFilter(strip.core, strip.slot, frames, left, right)
        renderMeter(strip.meter, left, right, frames)
        rackStrip(strip.core, strip.slot, frames, left, right)
    }
    return 0
}

struct MeterReading: Equatable {
    struct Lane: Equatable {
        var rms: Float = 0
        var peak: Float = 0
        var clipped = false
    }
    var left = Lane()
    var right = Lane()
    var clipped: Bool { left.clipped || right.clipped }
}

final class StudioMeter {
    private let strip: UnsafeMutablePointer<Strip>
    private let node: AVAudioUnitEQ
    var enabled = false { didSet { enableMeter(strip.pointee.meter, enabled) } }

    init(_ node: AVAudioUnitEQ, core: StudioCore, slot: Int, sampleRate: Double) throws {
        self.node = node
        strip = .allocate(capacity:1)
        strip.initialize(to:Strip(core:core, slot:UInt32(slot), meter:newMeter(sampleRate)))
        guard AudioUnitAddRenderNotify(node.audioUnit, finishStrip, strip) == noErr else {
            throw CocoaError(.featureUnsupported)
        }
    }

    deinit {
        AudioUnitRemoveRenderNotify(node.audioUnit, finishStrip, strip)
        releaseMeter(strip.pointee.meter)
        strip.deallocate()
    }

    var snapshot: MeterReading {
        func read(right: Bool) -> MeterReading.Lane {
            var lane = MeterReading.Lane()
            _ = readMeter(strip.pointee.meter, right, &lane.rms, &lane.peak)
            lane.clipped = rackClipped(strip.pointee.core, strip.pointee.slot, right)
            return lane
        }
        return MeterReading(left:read(right:false), right:read(right:true))
    }
}

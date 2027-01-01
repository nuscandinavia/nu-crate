import AVFoundation
import Combine

@_silgen_name("nu_rack_bus")
func rackBus(_ rack: StudioCore, _ frames: UInt32, _ left: StudioSamples, _ right: StudioSamples) -> Bool
@_silgen_name("nu_rack_ringing") func rackRinging(_ rack: StudioCore) -> Bool
@_silgen_name("nu_rack_listen") func rackListen(_ rack: StudioCore, _ booth: Bool, _ on: Bool)
@_silgen_name("nu_rack_heard")
func rackHeard(_ rack: StudioCore, _ booth: Bool, _ left: StudioSamples, _ right: StudioSamples, _ size: Int) -> Int
@_silgen_name("nu_phones_open")
func phonesOpen(_ rack: StudioCore, _ booth: Bool, _ device: UInt32, _ pair: UInt32, _ buffer: UInt32) -> StudioCore?
@_silgen_name("nu_phones_close") func phonesClose(_ rack: StudioCore, _ booth: Bool, _ phones: StudioCore?)
@_silgen_name("nu_phones_state") func phonesState(_ phones: StudioCore, _ out: UnsafeMutablePointer<Double>)
@_silgen_name("nu_mic_open")
func micOpen(_ rack: StudioCore, _ device: UInt32, _ channel: UInt32, _ buffer: UInt32) -> StudioCore?
@_silgen_name("nu_mic_close") func micClose(_ mic: StudioCore?)
@_silgen_name("nu_rack_voice") func rackVoice(_ rack: StudioCore) -> Float
@_silgen_name("nu_rack_taste") func rackTaste(_ rack: StudioCore) -> Double
@_silgen_name("nu_tape_name")
func tapeName(_ tag: UInt32, _ id: UnsafePointer<CChar>, _ artist: UnsafePointer<CChar>, _ title: UnsafePointer<CChar>)
@_silgen_name("nu_tape_start")
func tapeStart(_ rack: StudioCore, _ rate: Double, _ folder: UnsafePointer<CChar>, _ name: UnsafePointer<CChar>) -> Int32
@_silgen_name("nu_tape_stop") func tapeStop(_ rack: StudioCore)
@_silgen_name("nu_tape_state") func tapeState(_ rack: StudioCore, _ out: UnsafeMutablePointer<Double>)
@_silgen_name("nu_tape_report") func tapeReport(_ rack: StudioCore, _ out: UnsafeMutablePointer<UInt8>, _ size: Int) -> Int
@_silgen_name("nu_tape_rename")
func tapeRename(_ path: UnsafePointer<CChar>, _ name: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>, _ size: Int) -> Int
@_silgen_name("nu_tape_files") func tapeFiles(_ path: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>, _ size: Int) -> Int

@MainActor enum SoundNotes {
    static let said = PassthroughSubject<String, Never>()
}

enum SoundBus {
    static func source(_ core: StudioCore, _ format: AVAudioFormat) -> AVAudioSourceNode {
        AVAudioSourceNode(format:format) { silence, _, frames, data in
            withUnsafePointer(to:&data.pointee.mBuffers) { buffers in
                guard data.pointee.mNumberBuffers == 2,
                      let left = buffers[0].mData?.assumingMemoryBound(to:Float.self),
                      let right = buffers[1].mData?.assumingMemoryBound(to:Float.self) else { return kAudio_ParamError }
                if !rackBus(core, frames, left, right) { silence.pointee = true }
                return noErr
            }
        }
    }
}

extension StudioTransport {
    func setEffect(_ kind: Int, _ beats: Double, _ amount: Double) {
        StudioRack.shared.send(slot, .effect, Double(kind), beats, amount, other:slot)
    }
    func engage(_ on: Bool) { StudioRack.shared.send(slot, .engage, on ? 1 : 0, other:slot) }
    func setCue(_ on: Bool) { StudioRack.shared.setCue(on, slot) }
    func setGrid(first: Double, beat: Double, lead: Bool) { StudioRack.shared.send(slot, .grid, first, beat, lead ? 1 : 0) }
    func setTag(_ tag: UInt32) { StudioRack.shared.send(slot, .tag, Double(tag)) }
}

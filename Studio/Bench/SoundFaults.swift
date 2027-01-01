import AVFoundation
import AppKit

@_silgen_name("nu_stems_fill")
private func fill(_ reel: StudioCore, _ chunk: Int, _ vocals: UnsafePointer<Int16>, _ bass: UnsafePointer<Int16>, _ drums: UnsafePointer<Int16>)

@main struct SoundFaults {
    @MainActor static func main() throws {
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        StudioRack.stepping = true
        let f = try Fixture(4)
        let path = try f.drums("short", 1, [0, 0.5])
        let url = URL(fileURLWithPath:path)
        let stem = f.folder.appendingPathComponent("short.stems")
        let header: [UInt64] = [0x0a534d455453554e, 44100 << 32 | 1, 44100, 0xba4adab13c035eb5]
        try (header.withUnsafeBytes { Data($0) } + Data(count:64)).write(to:stem)
        let book = StemBook(stem.path)!
        let deck = Deck(number:1)
        let rack = StudioRack.shared
        let other = try StudioTransport()
        for playing in [false, true] {
            if playing {
                try other.load(AVAudioFile(forReading:url))
                try other.prepare()
                other.seek(0)
                other.play()
            }
            deck.load(id:"1", title:"Short", artist:"", key:"", genre:"", path:path, duration:1, bpm:120, first:0, hot:[:], memory:[])
            let owner = deck.player!.reel!
            let old = StemReel(owner, book)!
            owner.stems = old
            [Int16](repeating:1, count:88200).withUnsafeBufferPointer {
                fill(owner.core, 0, $0.baseAddress!, $0.baseAddress!, $0.baseAddress!)
            }
            deck.stems.switched(false)
            f.check("eject before delayed cleanup", deck.eject())
            _ = rack.render(512)
            f.wait(0.5) { false }
            withExtendedLifetime(owner) {
                f.check("stale cleanup leaves retired samples alone, playing \(playing)", old.ready(0))
            }
        }
        other.stop()
        try other.load(nil)
        let preview = SongPreview.shared
        preview.play("pending", path, 1, at:0, waits:true)
        rack.change(rate:44100)
        f.wait(0.5) { false }
        f.check("a master change cancels a pending preview", preview.song == nil)
        preview.stop()
        try other.load(AVAudioFile(forReading:url))
        let reel = other.reel!
        let away = f.folder.appendingPathComponent("away.wav")
        try FileManager.default.moveItem(at:url, to:away)
        reel.follow(0)
        f.wait(0.2) { reel.ready(0) }
        other.feed()
        f.check("a failed final chunk stays unread and warns", !reel.ready(0) && !reel.trim(0) && other.readIssue != nil)
        try FileManager.default.copyItem(at:away, to:url)
        f.wait(0.55) { reel.ready(0) }
        f.check("a replacement with the same format is refused", !reel.ready(0))
        try FileManager.default.removeItem(at:url)
        try FileManager.default.moveItem(at:away, to:url)
        f.wait { reel.ready(0) }
        other.feed()
        f.check("the original returns without a new seek", reel.ready(0) && reel.trim(0) && other.readIssue == nil)
        if reel.ready(0) {
            try other.prepare()
            other.seek(0.5)
            other.play()
            let sound = rack.render(4096)
            f.check("a seek after recovery plays actual samples", sound[0].contains { abs($0) > 0.01 })
            other.stop()
        }
        try other.load(nil)
        let outputs = [AudioOutput(id:1, uid:"main", name:"Main"), AudioOutput(id:2, uid:"side", name:"Side", ears:true)]
        var standard: AudioDeviceID = 1, changes = 0, previews = 0
        let audio = AudioOutputs(read:{ (outputs, standard) }, inputs:{ [] }, opens:{ _ in true })
        audio.changed = { changes += 1 }
        audio.masterChanged = { previews += 1 }
        audio.refresh()
        standard = 2
        audio.refresh()
        standard = 1
        audio.refresh()
        f.check("the default can change without reopening an explicit route", changes == 0 && previews == 2)
        audio.choose("side")
        f.check("unconfirmed headphones do not authorize preview", audio.playing?.ears == false)
        f.wait { audio.wanted == 2 }
        f.check("the approved route is recognized", audio.playing?.ears == true)
        audio.choose("")
        for booth in [false, true] {
            let attempts = DispatchSemaphore(value:0), ready = DispatchSemaphore(value:0)
            let opener = SideOutput.Opener(open:{ rack, _, _, _, _ in
                attempts.signal()
                return ready.wait(timeout:.now()) == .success ? rack : nil
            }, close:{ _, _, _ in })
            let side: SideOutput = booth ? Booth(audio:audio, opener:opener) : Headphones(audio:audio, opener:opener)
            side.choose("side|0")
            side.engine(true)
            f.wait(0.2) { side.refused }
            let attempted = attempts.wait(timeout:.now()) == .success
            f.check("failed side open is reported", attempted && side.refused && !side.live)
            ready.signal()
            for _ in 0..<5 { side.feed(); side.look() }
            f.check("retry waits", attempts.wait(timeout:.now()) == .timedOut)
            f.wait(2) { if !side.live { side.feed() }; return side.live }
            f.check("side retries while requested", side.live && !side.refused && attempts.wait(timeout:.now()) == .success)
            for _ in 0..<5 { side.look(); side.engine(true) }
            side.engine(false)
            f.wait(0.1) { false }
            f.check("a healthy side stays open", attempts.wait(timeout:.now()) == .timedOut)
            side.choose("")
        }
        for audio in [false, true] {
            let report: [String:Any] = ["path":path, "parts":[path], "cause":1, "audio":audio, "lists":!audio,
                                       "tracks":1, "seconds":2, "confirmed":1, "peak":0, "lost":0]
            let result = try JSONDecoder().decode(RecordingResult.self, from:JSONSerialization.data(withJSONObject:report))
            f.check("the disk warning names the failed write", !result.saved && result.warning?.contains(audio ? "cue sheet" : "incomplete") == true)
        }
        f.finish()
    }
}

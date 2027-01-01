import SwiftUI
import StudioKit

struct DeviceInfo:Decodable {let name,identity,filesystem:String;let freeBytes:UInt64}
struct ExportJob:Encodable {
    let destination:String
    let categories,sorts:[String]
    let subColumn:String
    var tracks:[Song]
    let usbIdentity:String?
    let lists:[Shelf]
    var playerFiles:[String:String]?=nil
    var profile:String?=nil
    var background:Int?=nil
    var colorNames:[String]?=nil
    var convert:Bool?=nil
    var edited:[String]?=nil
    var library:UsbOrder.Source?=nil
    func with(_ songs:[Song])->Self {var job=self;job.tracks=songs;return job}
}
struct ExportReceipt:Decodable {let verified:Bool;let tracks,playlists:Int;let destination:String;let bytes:Int64}
struct ExportProgress:Decodable,Equatable {
    var stage="preparing"
    var done=0,total=0
    var title=""
    var part=0.0
}
struct ExportStop:Decodable,LocalizedError {
    let error:String
    let canceled,partial:Bool
    var errorDescription:String? {error}
}
struct Readiness:Decodable {
    struct Item:Decodable,Identifiable {let id,note:String}
    let bytes:Int64
    let problems:[String:[Item]]
}
final class ExportLine:@unchecked Sendable {
    private let queue=DispatchQueue(label:"local.nu.studio.export",qos:.userInitiated)
    private var handle:FileHandle?
    private var canceled=false
    func send(_ request:Data,_ to:FileHandle) {
        queue.async {
            try? to.write(contentsOf:request)
            if self.canceled {try? to.close()} else {self.handle=to}
        }
    }
    func cancel() {
        queue.async {
            self.canceled=true
            try? self.handle?.close()
            self.handle=nil
        }
    }
}
enum ExportTool {
    private static func process(_ args:[String],_ job:(any Encodable)?,_ input:Pipe)throws->(Process,Data?){
        let p=Process()
        p.executableURL=studioHelper("Export/target/release/nu-studio-export");p.arguments=args
        p.standardInput=input
        _=fcntl(input.fileHandleForWriting.fileDescriptor,F_SETNOSIGPIPE,1)
        let payload=try job.map{try JSONEncoder().encode($0)}
        guard (payload?.count ?? 0) < 32*1024*1024 else{throw NSError(domain:"Studio",code:1,userInfo:[NSLocalizedDescriptionKey:"This selection is too large. Export fewer tracks or split the playlist."])}
        return (p,payload)
    }
    static func run(_ args:[String],job:(any Encodable)?=nil)throws->Data{
        let input=Pipe.sealed,pipe=Pipe.sealed,(p,payload)=try process(args,job,input)
        let over=DispatchSemaphore(value:0)
        p.standardOutput=pipe;p.standardError=pipe;p.terminationHandler={_ in over.signal()}
        try p.run()
        DispatchQueue.global().async {
            if let payload {try? input.fileHandleForWriting.write(contentsOf:payload)}
            try? input.fileHandleForWriting.close()
        }
        let out=pipe.fileHandleForReading.readDataToEndOfFile()
        over.wait()
        if p.terminationStatus != 0 {throw NSError(domain:"Studio",code:2,userInfo:[NSLocalizedDescriptionKey:String(decoding:out.suffix(800),as:UTF8.self).trimmingCharacters(in:.whitespacesAndNewlines)])}
        return out
    }
    static func follow(_ args:[String],_ job:any Encodable,_ line:ExportLine,_ report:(Data)->Void) async throws->Data {
        let input=Pipe.sealed,pipe=Pipe.sealed,(p,payload)=try process(args,job,input)
        let awake=args==["--preview"] ? nil:ProcessInfo.processInfo.beginActivity(options:.userInitiated,reason:"NU CRATE is working with a USB")
        defer{if let awake {ProcessInfo.processInfo.endActivity(awake)}}
        let over=AsyncStream<Void>{end in p.terminationHandler={_ in end.finish()}}
        p.standardOutput=pipe;p.standardError=FileHandle.nullDevice
        try p.run()
        line.send((payload ?? Data())+[UInt8(ascii:"\n")],input.fileHandleForWriting)
        var last=Data()
        for try await text in pipe.fileHandleForReading.bytes.lines {
            last=Data(text.utf8)
            report(last)
        }
        for await _ in over {}
        return last
    }
    static func watch(_ job:ExportJob,_ line:ExportLine,_ report:@escaping @Sendable (ExportProgress)->Void) async throws->ExportReceipt {
        let decoder=JSONDecoder()
        let last=try await follow(["--watch"],job,line) {
            if let step=try? decoder.decode(ExportProgress.self,from:$0) {report(step)}
        }
        if let stop=try? decoder.decode(ExportStop.self,from:last) {throw stop}
        guard let receipt=try? decoder.decode(ExportReceipt.self,from:last) else{
            throw ExportStop(error:"The export stopped unexpectedly. Check the destination before you use it.",canceled:false,partial:true)
        }
        return receipt
    }
}
struct ExportPanel:View {
    let lib:Library
    var body:some View{
        PlaylistManager(lib:lib,view:true)
            .frame(width:min(1040,(NSScreen.main?.visibleFrame.width ?? 1150)-80),
                   height:min(640,(NSScreen.main?.visibleFrame.height ?? 850)-165))
    }
}

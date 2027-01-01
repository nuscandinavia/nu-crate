import Foundation
import SwiftUI
import StudioKit

struct TempoReviews:Decodable {
    struct Entry:Decodable{
        let id,uuid,stamp,status,detail:String
        let bpm,first:Double
    }
    let reviews:[Entry]
}
@MainActor final class StudioTiming:ObservableObject {
    @Published var reviews=[String:TempoReviews.Entry]()
    @Published var issue:String?
    private var token=UUID()
    private var pending:DispatchWorkItem?
    private let worker=DispatchQueue(label:"nu.studio.tempo",qos:.utility)
    func refresh(_ lib:Library){
        guard AnalysisEngine.included,AnalysisSettings.on(AnalysisSettings.enabled),!lib.previews,lib.history.contains(where:{$0.action=="Change BPM"}) else{return}
        pending?.cancel()
        token=UUID()
        let generation=token
        let tool=studioHelper("Kernel/target/release/studio_tempo")
        let item=DispatchWorkItem{ [weak self,weak lib] in
            do{
                let p=Process(),pipe=Pipe.sealed
                p.executableURL=tool
                p.standardOutput=pipe
                try p.run()
                let bytes=pipe.fileHandleForReading.readDataToEndOfFile()
                p.waitUntilExit()
                guard p.terminationStatus==0 else{throw CocoaError(.fileReadUnknown)}
                let results=try JSONDecoder().decode(TempoReviews.self,from:bytes)
                DispatchQueue.main.async{
                    guard let self,let lib,self.token==generation else{return}
                    var active=[String:TempoReviews.Entry]()
                    for entry in results.reviews{
                        guard let s=lib.tracks[entry.id],s.uuid==entry.uuid,
                            abs(s.bpm-entry.bpm)<0.0001,abs(s.first-entry.first)<0.0001 else{continue}
                        active[s.id]=entry
                    }
                    self.reviews=active
                    self.issue=nil
                }
            }catch{
                DispatchQueue.main.async{guard let self,self.token==generation else{return}
                    self.issue="Tempo review unavailable. Your BPM edit is saved."
                }
            }
        }
        pending=item
        worker.asyncAfter(deadline:.now()+1.2,execute:item)
    }
}

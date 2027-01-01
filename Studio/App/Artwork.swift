import AVFoundation
import ImageIO
import os
import StudioKit
import SwiftUI
import UniformTypeIdentifiers

@_silgen_name("nu_cover_sort_key")
private func coverSortKey(_ pixels: UnsafePointer<UInt8>, _ width: Int, _ height: Int) -> UInt64

@MainActor final class CoverOrder: ObservableObject {
    private struct Source: Hashable, Sendable {
        let path: String, fallback: String?, custom: String?

        // Use the same artwork and centered square crop as the browser.
        func measure() async -> UInt64 {
            let side = 112
            guard let image = await TrackArt.load(path, fallback, width: side, override: custom),
                  !Task.isCancelled, let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let canvas = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
                                         bytesPerRow: 4 * side, space: space,
                                         bitmapInfo: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue),
                  let pixels = canvas.data else { return .max }
            let scale = CGFloat(side) / CGFloat(min(image.width, image.height))
            let w = CGFloat(image.width) * scale, h = CGFloat(image.height) * scale
            canvas.interpolationQuality = .medium
            canvas.draw(image, in: CGRect(x: (CGFloat(side) - w) / 2, y: (CGFloat(side) - h) / 2, width: w, height: h))
            return withExtendedLifetime(canvas) { coverSortKey(pixels.assumingMemoryBound(to: UInt8.self), side, side) }
        }
    }

    @Published private(set) var percent: Int?
    private var ranks = [Source: UInt64]()
    private var work: Task<Void, Never>?
    private var retryMissing = Date.distantPast

    deinit { work?.cancel() }
    func cancel() {
        work?.cancel()
        work = nil
        if percent != nil { percent = nil }
    }

    func invalidate(_ paths: Set<String>) {
        guard !ranks.isEmpty else { return }
        ranks = ranks.filter { !paths.contains($0.key.path) }
    }

    func keys(_ ids: [String], in lib: Library, missing: Double) -> [Double] {
        if Date() >= retryMissing {
            ranks = ranks.filter { $0.value != .max }
            retryMissing = Date().addingTimeInterval(300)
        }
        var pending = Set<Source>()
        let result = ids.map { id -> Double in
            guard let song = lib.tracks[id] else { return missing }
            let key = Source(path: song.path, fallback: song.artwork, custom: song.artOverride)
            guard let rank = ranks[key] else { pending.insert(key); return missing }
            return rank == .max ? missing : Double(rank)
        }
        guard !pending.isEmpty else { return result }
        // Cache only ranks. Keep rows still until the entire order is known.
        percent = 0
        let batch = pending
        work = Task(priority: .utility) { [weak self, weak lib] in
            for (index, key) in batch.enumerated() {
                guard !Task.isCancelled else { return }
                let value = await key.measure()
                guard !Task.isCancelled, let self else { return }
                ranks[key] = value
                let next = (index + 1) * 100 / batch.count
                if percent != next { percent = next }
            }
            self?.work = nil
            self?.percent = nil
            if lib?.sort == "Cover" { lib?.replay() }
        }
        return result
    }
}

enum TrackArt {
    private static let cache:NSCache<NSString,CGImage> = {
        let c=NSCache<NSString,CGImage>()
        c.countLimit=1500
        c.totalCostLimit=36*1024*1024
        return c
    }()
    // Serialize disk reads and JPEG decoding. A fast scroll should not
    // enqueue hundreds of high-resolution progressive JPEGs in memory.
    private actor Decoder {
        private var missing=[NSString:Date]()
        func recheck() {missing.removeAll()}
        private func image(_ source:CGImageSource?, width:Int, key:NSString) -> CGImage? {
            guard !Task.isCancelled,let source,CGImageSourceGetCount(source)>0 else{return nil}
            let shape=CGImageSourceCopyPropertiesAtIndex(source,0,nil) as? [CFString:Any]
            let sides=[kCGImagePropertyPixelWidth,kCGImagePropertyPixelHeight].compactMap {shape?[$0] as? Double}.filter {$0>0}
            let stretch=sides.count==2 ? min(2,sides.max()!/sides.min()!):1
            let options:[CFString:Any]=[kCGImageSourceCreateThumbnailFromImageAlways:true,
                kCGImageSourceCreateThumbnailWithTransform:true,kCGImageSourceThumbnailMaxPixelSize:Int(Double(width)*stretch),
                kCGImageSourceShouldCacheImmediately:true]
            guard let result=CGImageSourceCreateThumbnailAtIndex(source,0,options as CFDictionary) else{return nil}
            cache.setObject(result,forKey:key,cost:result.bytesPerRow*result.height)
            return result
        }

        func forget(_ path:String,width:Int) {cache.removeObject(forKey:"art:\(width):\(path)" as NSString)}

        func custom(_ path:String, width:Int) -> CGImage? {
            let key="art:\(width):\(path)" as NSString
            if let cached=cache.object(forKey:key) {return cached}
            return image(CGImageSourceCreateWithURL(URL(fileURLWithPath:path) as CFURL,nil),width:width,key:key)
        }

        func decode(_ path:String,fallback:String?,width:Int,override:String?) async -> CGImage? {
            if Task.isCancelled {return nil}
            if let override,let img=custom(override,width:width){return img}
            let key=TrackArt.key(path,fallback,width)
            if let img=cache.object(forKey:key){return img}
            if let seen=missing[key],Date().timeIntervalSince(seen)<300 {return nil}
            func jpeg(_ data:Data?)->CGImage?{
                guard let data else{return nil}
                return image(CGImageSourceCreateWithData(data as CFData,nil),width:width,key:key)
            }
            let url=URL(fileURLWithPath:path)
            if let result=jpeg(CueKernel.artwork(path)){return result}
            if Task.isCancelled {return nil}
            if let metadata=try? await AVURLAsset(url:url).load(.commonMetadata){
                for m in metadata where m.commonKey == .commonKeyArtwork {
                    if let result=jpeg(try? await m.load(.dataValue)){return result}
                }
            }
            if Task.isCancelled {return nil}
            let parent=url.deletingLastPathComponent()
            var files=[fallback,url.deletingPathExtension().appendingPathExtension("jpg").path].compactMap{$0}
            let beside=["cover.jpg","cover.jpeg","cover.png"]
            files.append(contentsOf:beside.map{parent.appendingPathComponent($0).path})
            for file in files where !file.isEmpty && FileManager.default.fileExists(atPath:file) {
                if let img=image(CGImageSourceCreateWithURL(URL(fileURLWithPath:file) as CFURL,nil),width:width,key:key){return img}
            }
            if !Task.isCancelled {
                if missing.count>20_000 {missing.removeAll()}
                missing[key]=Date()
            }
            return nil
        }
    }
    private static let decoder=Decoder()
    static func cached(_ path:String,_ fallback:String?,width:Int,override:String?)->CGImage? {
        if let override {return cache.object(forKey:"art:\(width):\(override)" as NSString)}
        return cache.object(forKey:key(path,fallback,width))
    }
    private static let edits=OSAllocatedUnfairLock(initialState:[String:Int]())
    /// How often the file changed on disk since the app opened. A picture belongs to one version.
    static func version(_ path:String)->Int {edits.withLock {$0.isEmpty ? 0:$0[path] ?? 0}}
    private static func key(_ path:String,_ fallback:String?,_ width:Int)->NSString {
        let turn=version(path)
        return "\(width):\(path)\0\(fallback ?? "")\(turn==0 ? "":"\0\(turn)")" as NSString
    }
    /// Reads these covers again where they are on screen. The old ones stay until the new ones are ready.
    @MainActor static func renew(_ paths:Set<String>,pictures:[String]=[]) async {
        edits.withLock {all in for path in paths {all[path,default:0]+=1}}
        for file in pictures {for width in [72,112,160] {await decoder.forget(file,width:width)}}
        await decoder.recheck()
        StudioCovers.changed.send(paths)
    }
    static func load(_ path:String,_ fallback:String?=nil,width:Int=160,override:String?=nil) async -> CGImage? {
        await decoder.decode(path,fallback:fallback,width:width,override:override)
    }

    @MainActor static func choose(for song:Song, in lib:Library, ids:[String]=[]) {
        guard let window=NSApp.keyWindow,window.attachedSheet == nil else{return}
        let panel=NSOpenPanel()
        panel.allowedContentTypes=[.image]
        let targets=ids.isEmpty ? [song.id]:ids
        let name=targets.count==1 ? "“\(song.title)”":"\(targets.count.formatted()) tracks"
        panel.message="Choose a cover for \(name). It is saved in the track file as a JPEG."
        panel.prompt="Choose"
        panel.beginSheetModal(for:window) { response in
            guard response == .OK,let file=panel.url,file.isFileURL else{return}
            Task { @MainActor in
                guard let data=await Task.detached(operation:{try? Data(contentsOf:file)}).value else {
                    lib.hint("This picture could not be read. Choose another file.")
                    return
                }
                await take(data,for:targets,in:lib)
            }
        }
    }
    @MainActor static func take(_ data:Data,for ids:[String],in lib:Library) async {
        guard let covers=lib.covers else{return}
        await covers.set(data,for:ids,in:lib)
    }
}

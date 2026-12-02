// AVFoundation backend for the Node iOS guest. One process per worker; stdin EOF releases audio output.
import AVFoundation
import Foundation
import ImageIO
import UniformTypeIdentifiers

typealias Object = [String: Any]
struct MediaError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

var outputs: [Int: AVAudioPlayer] = [:]
func selections(_ asset: AVAsset, _ characteristic: AVMediaCharacteristic) -> [Object] {
    guard let group = asset.mediaSelectionGroup(forMediaCharacteristic: characteristic) else { return [] }
    return group.options.compactMap { option in
        guard let language = option.locale?.identifier else { return nil }
        return ["language": language, "label": option.displayName, "isDefault": group.defaultOption == option,
                "autoSelect": !option.hasMediaCharacteristic(.isAuxiliaryContent)]
    }
}

func handle(_ request: Object) throws -> Object {
    let id = request["player"] as? Int ?? 0
    if request["method"] as? String == "stop" {
        outputs.removeValue(forKey: id)?.stop()
        return [:]
    }
    guard let path = request["path"] as? String else { throw MediaError("Missing media path") }
    let url = URL(fileURLWithPath: path)
    let asset = AVURLAsset(url: url)
    switch request["method"] as? String {
    case "probe":
        let duration = asset.duration.seconds
        guard duration.isFinite, asset.isPlayable else { throw MediaError("Cannot play \(url.lastPathComponent)") }
        let video = asset.tracks(withMediaType: .video).map { track -> Object in
            let size = track.naturalSize.applying(track.preferredTransform)
            return ["id": String(track.trackID), "isSupported": track.isPlayable, "frameRate": track.nominalFrameRate,
                    "averageBitrate": Int(track.estimatedDataRate), "size": ["width": abs(size.width), "height": abs(size.height)]]
        }
        return ["duration": duration, "availableVideoTracks": video,
                "availableAudioTracks": selections(asset, .audible), "availableSubtitleTracks": selections(asset, .legible)]
    case "frame":
        guard let output = request["output"] as? String else { throw MediaError("Missing frame destination") }
        let generator = AVAssetImageGenerator(asset: asset)
        generator.appliesPreferredTrackTransform = true
        generator.requestedTimeToleranceBefore = .zero
        generator.requestedTimeToleranceAfter = .zero
        generator.maximumSize = CGSize(width: request["maxWidth"] as? Double ?? 0, height: request["maxHeight"] as? Double ?? 0)
        var actual = CMTime.zero
        let time = CMTime(seconds: request["time"] as? Double ?? 0, preferredTimescale: 60000)
        let image = try generator.copyCGImage(at: time, actualTime: &actual)
        guard let writer = CGImageDestinationCreateWithURL(URL(fileURLWithPath: output) as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw MediaError("Cannot create frame") }
        CGImageDestinationAddImage(writer, image, nil)
        guard CGImageDestinationFinalize(writer) else { throw MediaError("Cannot write frame") }
        return ["actualTime": actual.seconds, "width": image.width, "height": image.height, "path": output]
    case "output":
        let player: AVAudioPlayer
        if let previous = outputs[id], previous.url == url { player = previous }
        else { player = try AVAudioPlayer(contentsOf: url); outputs[id] = player }
        player.enableRate = true
        player.currentTime = request["time"] as? Double ?? 0
        player.volume = (request["volume"] as? NSNumber)?.floatValue ?? 1
        player.rate = (request["rate"] as? NSNumber)?.floatValue ?? 1
        guard player.play() else { throw MediaError("Audio output unavailable") }
        return [:]
    case "sample":
        let file = try AVAudioFile(forReading: url)
        file.framePosition = min(file.length, AVAudioFramePosition((request["time"] as? Double ?? 0) * file.processingFormat.sampleRate))
        guard let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 1024) else { throw MediaError("Cannot allocate sample") }
        try file.read(into: buffer)
        guard let channels = buffer.floatChannelData else { throw MediaError("Cannot decode PCM") }
        return ["sampleRate": buffer.format.sampleRate, "channels": (0..<Int(buffer.format.channelCount)).map { ["frames": Array(UnsafeBufferPointer(start: channels[$0], count: Int(buffer.frameLength)))] }]
    default: throw MediaError("Unknown playback operation")
    }
}

while let line = readLine() {
    autoreleasepool {
        var reply: Object = [:]
        do {
            let request = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Object ?? [:]
            reply["id"] = request["id"]
            reply["result"] = try handle(request)
        } catch { reply["error"] = error.localizedDescription }
        if let data = try? JSONSerialization.data(withJSONObject: reply) {
            FileHandle.standardOutput.write(data + Data([10]))
        }
    }
}

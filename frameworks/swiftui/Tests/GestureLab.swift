import SwiftUI

// Wire-test app for gestures (protocol section L): every case shows its state as text, so wire_test.py can drive
// touches at each gesture key and read the result. Not a visual reference.

/// A custom gesture: its body is what gets recognized.
struct DoubleTap: Gesture {
    var body: some Gesture<Void> { TapGesture(count: 2) }
}

struct GestureLab: View {
    @State private var total = CGSize.zero
    @GestureState private var live = CGSize.zero
    @State private var globalAt = CGPoint.zero
    @State private var longs = 0
    @State private var pressing = false
    @State private var doubles = 0
    @State private var tapAt = CGPoint.zero
    @State private var scale: CGFloat = 1
    @State private var angle = 0.0
    @State private var pinchDone = ""
    @State private var seq = "idle"
    @State private var excl = "none"
    @State private var nested = ""
    @State private var custom = 0
    @State private var masked = ""
    @GestureState private var held = false
    @State private var combo = ""
    @State private var only = ""
    @State private var hidden = 0
    @State private var either = ""
    @State private var off = 0
    @State private var priority = ""
    @State private var exclusiveWait = ""
    @State private var prediction = 0
    @State private var tapsA = ""
    @State private var tapsB = ""
    @State private var tapsC = ""
    @State private var tapsD = ""
    @State private var spatial = ""

    var body: some View {
        VStack {
            Text("Drag \(Int(live.width)) total \(Int(total.width)) global \(Int(globalAt.x))")
                .gesture(
                    DragGesture()
                        .updating($live) { v, s, _ in s = v.translation }
                        .onEnded { v in total.width += v.translation.width }
                        .simultaneously(with: DragGesture(minimumDistance: 0, coordinateSpace: .global).onChanged { globalAt = $0.location })
                )
            Text("Long \(longs) pressing \(pressing ? "yes" : "no") held \(held ? "yes" : "no")")
                .onLongPressGesture(minimumDuration: 0.5, perform: { longs += 1 }, onPressingChanged: { pressing = $0 })
                .simultaneousGesture(LongPressGesture(minimumDuration: 2).updating($held) { v, s, _ in s = v })
            Text("Double \(doubles)")
                .onTapGesture(count: 2) { doubles += 1 }
            Text("Tap at \(Int(tapAt.x)),\(Int(tapAt.y))")
                .gesture(SpatialTapGesture().onEnded { tapAt = $0.location })
            Text("Pinch \(Int((scale * 100).rounded())) turn \(Int(angle.rounded())) \(pinchDone)")
                .gesture(
                    MagnifyGesture().onChanged { scale = $0.magnification }
                        .simultaneously(with: RotateGesture().onChanged { angle = $0.rotation.degrees })
                        .onEnded { _ in pinchDone = "done" }
                )
            Text("Seq \(seq)")
                .gesture(
                    LongPressGesture(minimumDuration: 0.3)
                        .sequenced(before: DragGesture(minimumDistance: 0))
                        .onChanged { v in
                            switch v {
                            case .first: seq = "pressing"
                            case .second(_, let d): seq = "dragging \(Int(d?.translation.width ?? 0))"
                            }
                        }
                        .onEnded { _ in seq = "done" }
                )
            Text("Excl \(excl)")
                .gesture(
                    TapGesture(count: 2).map { "double" }
                        .exclusively(before: DragGesture().map { _ in "drag" })
                        .onEnded { v in
                            switch v {
                            case .first(let s), .second(let s): excl = s
                            }
                        }
                )
            Text("Nested \(nested)")
                .gesture(TapGesture().onEnded { nested += "c" })
                .padding()
                .gesture(TapGesture().onEnded { nested += "p" })
                .padding()
                .highPriorityGesture(DragGesture().onEnded { _ in nested += "H" })
                .simultaneousGesture(TapGesture().onEnded { nested += "s" })
            VStack {
            Text("Custom \(custom)")
                .gesture(AnyGesture(DoubleTap().onEnded { custom += 1 }))
            HStack {
                Text("Masked \(masked)")
                    .gesture(TapGesture().onEnded { masked += "c" })
            }
            .gesture(TapGesture().onEnded { masked += "p" }, including: .subviews)
            Text("Combo \(combo)")
                .gesture(DragGesture().onEnded { _ in combo += "d" })
                .onLongPressGesture(minimumDuration: 0.3, perform: { combo += "L" }, onPressingChanged: { if $0 { combo += "+" } })
            HStack {
                Text("Only \(only)")
                    .gesture(TapGesture().onEnded { only += "c" })
                Text("button").onTapGesture { only += "b" }
            }
            .gesture(TapGesture().onEnded { only += "p" }, including: .gesture)
            Text("Hidden \(hidden)")
                .gesture(TapGesture().onEnded { hidden += 1 }, isEnabled: false)
            Text("Either \(either)")
                .gesture(TapGesture().onEnded { either += "1" }.exclusively(before: TapGesture().onEnded { either += "2" }))
            Text("Off \(off)")
                .gesture(TapGesture().onEnded { off += 1 })
                .disabled(true)
            VStack {
            Text("Priority \(priority)")
                .gesture(DragGesture(minimumDistance: 5).onChanged { _ in priority += "d" }.onEnded { _ in priority += "D" })
                .highPriorityGesture(LongPressGesture(minimumDuration: 0.3, maximumDistance: 100).onEnded { _ in priority += "L" })
            Text("Wait \(exclusiveWait)")
                .gesture(LongPressGesture(minimumDuration: 0.3, maximumDistance: 100).onEnded { _ in exclusiveWait += "L" }
                    .exclusively(before: DragGesture(minimumDistance: 5).onChanged { _ in exclusiveWait += "d" }.onEnded { _ in exclusiveWait += "D" }))
            Text("Prediction \(prediction)")
                .gesture(DragGesture(minimumDistance: 0).onEnded { prediction = Int($0.predictedEndLocation.x.rounded()) })
            Text("TapsA \(tapsA)").onTapGesture { tapsA += "s" }.highPriorityGesture(TapGesture(count: 2).onEnded { tapsA += "d" })
            Text("TapsB \(tapsB)").onTapGesture(count: 2) { tapsB += "d" }.onTapGesture { tapsB += "s" }
            Text("TapsC \(tapsC)").onTapGesture { tapsC += "s" }.onTapGesture(count: 2) { tapsC += "d" }
            Text("TapsD \(tapsD)").gesture(TapGesture(count: 2).onEnded { tapsD += "d" }.exclusively(before: TapGesture().onEnded { tapsD += "s" }))
            Text("Spatial \(spatial)").gesture(SpatialEventGesture().onChanged { events in
                if !events.isEmpty {
                    let e = events[events.startIndex]
                    spatial = "\(events.count):\(Int(e.location.x)):\(e.kind == .touch):\(e.phase == .active)"
                    if e.phase == .cancelled { spatial += ":cancelled" }
                }
            }.onEnded { events in
                if let e = events.first { spatial += ":\(e.phase == .ended):\(events[e.id] != nil)" }
            })
            }
            }
        }
    }
}

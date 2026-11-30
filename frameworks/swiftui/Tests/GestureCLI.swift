import SwiftUI

struct GestureCLI: View {
    @State private var a = ""
    @State private var b = ""
    @State private var c = ""
    @State private var d = ""
    var body: some View {
        VStack {
            Text("A\(a)").onTapGesture { a += "s" }.highPriorityGesture(TapGesture(count: 2).onEnded { a += "d" })
            Text("B\(b)").onTapGesture(count: 2) { b += "d" }.onTapGesture { b += "s" }
            Text("C\(c)").onTapGesture { c += "s" }.onTapGesture(count: 2) { c += "d" }
            Text("D\(d)").gesture(TapGesture(count: 2).onEnded { d += "d" }.exclusively(before: TapGesture().onEnded { d += "s" }))
        }
    }
}

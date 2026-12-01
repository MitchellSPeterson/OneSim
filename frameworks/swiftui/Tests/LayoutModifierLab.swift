import SwiftUI

// Wire-test app for layout, safe-area and hit-testing modifiers and coordinate spaces (protocol section AA).
// layout_modifier_test.py checks every overload's wire form and drives geometry and gestures. Not a visual reference.

@main
struct LayoutModifierLab: App {
    var body: some Scene { WindowGroup { LabView() } }
}

struct LabView: View {
    @State private var tap = "none"
    @State private var drag = "none"
    @State private var global = "none"

    var body: some View {
        VStack {
            Group {
            Text("fixed").fixedSize()
            Text("fixed-v").fixedSize(horizontal: false, vertical: true)
            Text("hidden").hidden()
            Text("z").zIndex(2.5)
            Text("pos").position(x: 3, y: 4)
            Text("pos-point").position(CGPoint(x: 5, y: 6))
            Text("pos-default").position()
            Text("ignore").ignoresSafeArea()
            }
            Group {
            Text("ignore-kb").ignoresSafeArea(.keyboard, edges: .bottom)
            Text("ignore-none").ignoresSafeArea([], edges: [])
            Text("edges").edgesIgnoringSafeArea(.horizontal)
            Text("inset").safeAreaInset(edge: .top, alignment: .leading, spacing: 3) { Text("inset-top") }
            Text("insets")
                .safeAreaInset(edge: .trailing, alignment: .bottom) { Text("inset-side") }
                .safeAreaInset(edge: .bottom) { Text("inset-bottom") }
                .safeAreaInset(edge: .bottom, spacing: -4) { Text("inset-bottom2") }
            Text("pad").safeAreaPadding(EdgeInsets(top: 1, leading: 2, bottom: 3, trailing: 4))
            Text("pad-h").safeAreaPadding(.horizontal)
            }
            Group {
            Text("pad-len").safeAreaPadding(7)
            Text("pad-edges").safeAreaPadding(.bottom, 9)
            Text("shape").contentShape(Circle())
            Text("shape-kind").contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: 4), eoFill: true)
            Text("shape-both").contentShape([.interaction, .dragPreview], Rectangle()).contentShape(Capsule())
            Text("nohit").allowsHitTesting(false)
            Text("hit").allowsHitTesting(true)
            Text("border").border(Color.red, width: 2)
            Text("border-default").border(Color.blue)
            }
            Group {
            Text("ratio").aspectRatio(2, contentMode: .fit)
            Text("ratio-size").aspectRatio(CGSize(width: 3, height: 1), contentMode: .fill)
            Text("ratio-zero").aspectRatio(CGSize(width: 3, height: 0), contentMode: .fit)
            Text("ratio-nil").aspectRatio(contentMode: .fill)
            Text("fit").scaledToFit()
            Image(systemName: "star").resizable().scaledToFill()
            }
            VStack {
                GeometryReader { g in
                    Text("named \(Int(g.frame(in: .named("box")).minX)),\(Int(g.frame(in: .named("box")).minY))"
                        + " proto \(Int(g.frame(in: NamedCoordinateSpace.named("box")).minY))"
                        + " bounds \(g.bounds(of: .named("box")).map { "\(Int($0.minX)),\(Int($0.minY)),\(Int($0.width))" } ?? "nil")"
                        + " missing \(Int(g.frame(in: .named("nope")).minX)) \(g.bounds(of: .named("nope")) == nil)"
                        + " local \(Int(g.frame(in: .local).minX)) \(Int(g.frame(in: LocalCoordinateSpace.local).minX))"
                        + " global \(Int(g.frame(in: .global).minX)) \(Int(g.frame(in: GlobalCoordinateSpace.global).minX))"
                        + " legacy \(Int(g.frame(in: .named(7)).minY))")
                }
                Text("tap \(tap)").onTapGesture(coordinateSpace: .named("box")) { tap = "\(Int($0.x)),\(Int($0.y))" }
                Text("drag \(drag)").gesture(DragGesture(minimumDistance: 0, coordinateSpace: NamedCoordinateSpace.named("box"))
                    .onEnded { drag = "\(Int($0.location.x)),\(Int($0.location.y))" })
                Text("global \(global)").gesture(SpatialTapGesture(coordinateSpace: GlobalCoordinateSpace.global)
                    .onEnded { global = "\(Int($0.location.x)),\(Int($0.location.y))" })
            }
            .coordinateSpace(.named("box"))
            .coordinateSpace(name: 7)
            ScrollView {
                GeometryReader { g in
                    Text("scroll \(Int(g.frame(in: .scrollView).minY)) v \(Int(g.frame(in: .scrollView(axis: .vertical)).minY))"
                        + " h \(Int(g.frame(in: .scrollView(axis: .horizontal)).minY))")
                }
            }
        }
    }
}

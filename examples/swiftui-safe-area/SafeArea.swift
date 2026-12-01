import SwiftUI

// Safe area, layout and hit-testing modifiers: ignoresSafeArea, safeAreaInset, safeAreaPadding, fixedSize,
// hidden, zIndex, position, border, aspectRatio and named coordinate spaces. Each menu button opens one page.
// Builds unchanged against Apple's SwiftUI.

@main
struct SafeAreaApp: App {
    var body: some Scene {
        WindowGroup { SafeAreaRoot() }
    }
}

private let sky = Color(red: 0.80, green: 0.89, blue: 1.00)
private let sun = Color(red: 1.00, green: 0.62, blue: 0.20)
private let leaf = Color(red: 0.30, green: 0.70, blue: 0.40)
private let plum = Color(red: 0.60, green: 0.40, blue: 0.85)
private let sand = Color(red: 0.98, green: 0.90, blue: 0.55)

struct SafeAreaRoot: View {
    @State private var page = ""
    var body: some View {
        switch page {
        case "Ignore": IgnorePage()
        case "Insets": InsetPage()
        case "Inset sides": InsetSidesPage()
        case "Padding": PaddingPage()
        case "Layout": LayoutPage()
        case "Spaces": SpacesPage()
        default:
            VStack(spacing: 12) {
                ForEach(["Ignore", "Insets", "Inset sides", "Padding", "Layout", "Spaces"], id: \.self) { name in
                    Button(name) { page = name }
                }
            }
        }
    }
}

struct IgnorePage: View {
    var body: some View {
        ZStack {
            sky.ignoresSafeArea()
            VStack(spacing: 0) {
                Text("Top edge")
                    .frame(maxWidth: .infinity)
                    .padding(8)
                    .background(sun.ignoresSafeArea(edges: .top))
                Spacer()
                HStack(spacing: 12) {
                    leaf.frame(width: 60, height: 40)
                    plum.frame(width: 60, height: 40).ignoresSafeArea(.container, edges: .horizontal)
                    Text("Keyboard only").ignoresSafeArea(.keyboard)
                }
                Spacer()
                Text("Bottom bar")
                    .frame(maxWidth: .infinity)
                    .padding(12)
                    .background(plum.opacity(0.5).edgesIgnoringSafeArea(.bottom))
            }
        }
    }
}

struct InsetPage: View {
    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                ForEach(1...14, id: \.self) { i in
                    Text("Row \(i)")
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background(sky)
                }
            }
            .padding(.horizontal, 16)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            Text("Bottom inset")
                .frame(maxWidth: .infinity)
                .padding(12)
                .background(sand)
        }
        .safeAreaInset(edge: .top, alignment: .leading, spacing: 8) {
            Text("Top inset")
                .padding(8)
                .background(sun)
        }
    }
}

struct InsetSidesPage: View {
    var body: some View {
        sky
            .overlay(Text("Content"))
            .safeAreaInset(edge: .leading, spacing: 4) {
                leaf.frame(width: 40)
            }
            .safeAreaInset(edge: .trailing, alignment: .top) {
                Text("Side").padding(6).background(sand)
            }
            .safeAreaInset(edge: .bottom, alignment: .trailing, spacing: 10) {
                Text("Trailing").padding(8).background(sun)
            }
    }
}

struct PaddingPage: View {
    var body: some View {
        VStack(spacing: 16) {
            ScrollView(.horizontal) {
                HStack(spacing: 10) {
                    ForEach(1...5, id: \.self) { i in
                        Text("Card \(i)")
                            .frame(width: 140, height: 80)
                            .background(sun)
                    }
                }
            }
            .safeAreaPadding(.horizontal, 40)
            sky
                .overlay(Text("Padded 24"))
                .safeAreaPadding(24)
                .background(leaf)
            sky
                .overlay(Text("Insets"))
                .safeAreaPadding(EdgeInsets(top: 4, leading: 30, bottom: 12, trailing: 8))
                .background(plum)
            ScrollView {
                VStack(spacing: 6) {
                    ForEach(1...8, id: \.self) { i in
                        Text("Item \(i)").frame(maxWidth: .infinity).background(sand)
                    }
                }
            }
            .safeAreaPadding(.vertical)
            .background(sky)
        }
    }
}

struct LayoutPage: View {
    var body: some View {
        VStack(spacing: 14) {
            Text("This label is never wrapped")
                .fixedSize()
                .frame(width: 120)
                .border(Color.red)
            Text("Fixed vertical keeps every line of this text")
                .fixedSize(horizontal: false, vertical: true)
                .frame(width: 150, height: 20)
                .border(Color.blue, width: 2)
            HStack {
                Text("Visible")
                Text("Hidden").hidden()
                Text("End")
            }
            .border(Color.gray)
            HStack(spacing: -20) {
                Circle().fill(Color.red).frame(width: 50, height: 50).zIndex(2)
                Circle().fill(Color.green).frame(width: 50, height: 50)
                Circle().fill(Color.blue).frame(width: 50, height: 50).zIndex(1)
            }
            ZStack {
                sun.frame(width: 60, height: 60).zIndex(1)
                plum.frame(width: 100, height: 40)
            }
            HStack(spacing: 12) {
                sun.aspectRatio(2, contentMode: .fit)
                    .frame(width: 100, height: 100)
                    .border(Color.black, width: 2)
                leaf.aspectRatio(CGSize(width: 1, height: 2), contentMode: .fit)
                    .frame(height: 60)
                plum.aspectRatio(1, contentMode: .fill)
                    .frame(width: 80, height: 40)
                    .clipped()
                Circle().fill(Color.blue).scaledToFit().frame(width: 60, height: 30)
            }
            Text("Positioned")
                .position(x: 80, y: 20)
                .frame(height: 40)
                .border(sun, width: 3)
            Text("Gradient border")
                .padding(10)
                .border(LinearGradient(colors: [Color.red, Color.blue], startPoint: .leading, endPoint: .trailing), width: 4)
        }
        .padding(16)
    }
}

struct SpacesPage: View {
    var body: some View {
        VStack(spacing: 20) {
            Text("Coordinate spaces")
            VStack(alignment: .leading) {
                GeometryReader { g in
                    VStack(alignment: .leading, spacing: 4) {
                        Text("card \(Int(g.frame(in: .named("card")).minY))")
                        Text("legacy \(Int(g.frame(in: .named("legacy")).minX))")
                        Text("local \(Int(g.frame(in: .local).minY))")
                        Text("global \(Int(g.frame(in: .global).minY))")
                        Text("bounds \(Int(g.bounds(of: .named("card"))?.minY ?? -1))")
                    }
                }
                .frame(height: 120)
                .padding(.top, 30)
                .padding(.leading, 12)
            }
            .coordinateSpace(.named("card"))
            .border(Color.gray)
            .padding(.horizontal, 24)
            .coordinateSpace(name: "legacy")
        }
    }
}

import SwiftUI

// Wire-test app for Liquid Glass container, morphing ID, union, transition, ellipse, and interactive APIs.

@main
struct GlassLab: App {
    var body: some Scene { WindowGroup { GlassLabView() } }
}

struct GlassLabView: View {
    @Namespace private var ns
    @State private var expanded = false
    @State private var enabled = true

    var body: some View {
        VStack(spacing: 16) {
            GlassEffectContainer(spacing: 18) {
                HStack(spacing: 12) {
                    Text("Primary")
                        .glassEffect(.regular.tint(.blue).interactive())
                        .glassEffectID("primary", in: ns)
                        .glassEffectTransition(.matchedGeometry)
                    if expanded {
                        Text("Extra")
                            .glassEffect(.clear, in: .circle)
                            .glassEffectID("extra", in: ns)
                            .glassEffectTransition(.materialize)
                    } else {
                        Text("Compact")
                            .glassEffect(.regular, in: .capsule)
                            .glassEffectID("extra", in: ns)
                            .glassEffectTransition(.identity)
                    }
                    Text("Pill A")
                        .glassEffect(.regular, in: .ellipse)
                        .glassEffectUnion(id: "u1", namespace: ns)
                    Text("Pill B")
                        .glassEffect(.regular, in: .rect(cornerRadius: 12))
                        .glassEffectUnion(id: "u1", namespace: ns)
                }
            }
            Text("Gated")
                .glassEffect(.regular, in: .capsule, isEnabled: enabled)
                .glassEffectID(Optional<String>.none, in: ns)
                .glassEffectUnion(id: Optional<String>.none, namespace: ns)
            Button("Toggle") {
                expanded.toggle()
                enabled.toggle()
            }
        }
    }
}

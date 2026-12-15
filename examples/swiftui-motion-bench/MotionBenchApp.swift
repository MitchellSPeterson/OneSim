import SwiftUI

@main
struct MotionBenchApp: App {
    var body: some Scene {
        WindowGroup {
            MotionBenchRootView()
        }
    }
}

struct MotionBenchRootView: View {
    @State private var tab = 0

    var body: some View {
        TabView(selection: $tab) {
            ScrollBenchTab()
                .tabItem { Label("Scroll", systemImage: "scroll") }
                .tag(0)

            PresentationBenchTab()
                .tabItem { Label("Modals", systemImage: "rectangle.stack") }
                .tag(1)

            NavigationAndControlsTab()
                .tabItem { Label("Controls", systemImage: "slider.horizontal.3") }
                .tag(2)

            SpringsAndGesturesTab()
                .tabItem { Label("Motion", systemImage: "waveform.path.ecg") }
                .tag(3)
        }
    }
}

// MARK: - 1. Scroll & Paging Bench

struct ScrollBenchTab: View {
    enum Mode: String, CaseIterable {
        case vertical = "Vertical"
        case short = "Short"
        case paging = "Paging"
        case aligned = "Aligned"
    }

    @State private var mode: Mode = .vertical

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                Picker("Scroll Mode", selection: $mode) {
                    ForEach(Mode.allCases, id: \.self) { m in
                        Text(m.rawValue).tag(m)
                    }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)

                switch mode {
                case .vertical:
                    ScrollViewReader { proxy in
                        ScrollView {
                            VStack(spacing: 10) {
                                HStack {
                                    Button("Jump Bottom") {
                                        withAnimation(.easeInOut(duration: 0.45)) {
                                            proxy.scrollTo("row-29", anchor: .bottom)
                                        }
                                    }
                                    .buttonStyle(.borderedProminent)
                                    .id("scroll-top-btn")

                                    Button("Jump Mid") {
                                        withAnimation(.spring) {
                                            proxy.scrollTo("row-15", anchor: .center)
                                        }
                                    }
                                    .buttonStyle(.bordered)
                                }
                                .padding(.top, 4)

                                ForEach(0..<30, id: \.self) { i in
                                    HStack {
                                        Text("Scroll Row \(i)")
                                            .font(.headline)
                                        Spacer()
                                        Text("#\(i)")
                                            .foregroundStyle(.secondary)
                                    }
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 16)
                                    .background(Color.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 12))
                                    .id("row-\(i)")
                                }
                            }
                            .padding(.horizontal, 16)
                        }
                    }

                case .short:
                    ScrollView {
                        VStack(spacing: 12) {
                            Text("Short Non-Overflowing Content")
                                .font(.headline)
                            Text("Default SwiftUI iOS behavior should only bounce when content fits or if always-bounce is active.")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        .padding(20)
                    }

                case .paging:
                    ScrollView(.horizontal) {
                        HStack(spacing: 0) {
                            ForEach(0..<4, id: \.self) { page in
                                RoundedRectangle(cornerRadius: 20)
                                    .fill(pageColor(page))
                                    .frame(width: 360, height: 280)
                                    .overlay(
                                        Text("Page \(page)")
                                            .font(.title.bold())
                                            .foregroundStyle(.white)
                                    )
                                    .padding(.horizontal, 21)
                            }
                        }
                        .scrollTargetLayout()
                    }
                    .scrollTargetBehavior(.paging)
                    .padding(.top, 24)
                    Spacer()

                case .aligned:
                    ScrollView(.horizontal) {
                        HStack(spacing: 12) {
                            ForEach(0..<6, id: \.self) { idx in
                                RoundedRectangle(cornerRadius: 18)
                                    .fill(pageColor(idx))
                                    .frame(width: 260, height: 240)
                                    .overlay(
                                        Text("Card \(idx)")
                                            .font(.title2.bold())
                                            .foregroundStyle(.white)
                                    )
                            }
                        }
                        .scrollTargetLayout()
                        .padding(.horizontal, 16)
                    }
                    .scrollTargetBehavior(.viewAligned)
                    .padding(.top, 24)
                    Spacer()
                }
            }
            .navigationTitle("Scroll Bench")
        }
    }

    private func pageColor(_ i: Int) -> Color {
        switch i % 4 {
        case 0: return .blue
        case 1: return .purple
        case 2: return .orange
        default: return .green
        }
    }
}

// MARK: - 2. Presentation Bench

struct PresentationBenchTab: View {
    @State private var showDetentSheet = false
    @State private var showLockedSheet = false
    @State private var showCover = false
    @State private var showAlert = false
    @State private var showDialog = false
    @State private var showPopover = false
    @State private var lastEvent = "None"

    var body: some View {
        NavigationStack {
            List {
                Section("Status") {
                    Text("Last Event: \(lastEvent)")
                }

                Section("Sheets & Covers") {
                    Button("Medium + Large Sheet") { showDetentSheet = true }
                    Button("Locked Sheet (No Dismiss)") { showLockedSheet = true }
                    Button("Full Screen Cover") { showCover = true }
                }

                Section("Alerts, Dialogs, Popovers & Menus") {
                    Button("Show Alert") { showAlert = true }
                    Button("Show Dialog") { showDialog = true }
                        .confirmationDialog("Choose Action", isPresented: $showDialog) {
                            Button("Action One") { lastEvent = "Dialog One" }
                            Button("Delete", role: .destructive) { lastEvent = "Dialog Delete" }
                            Button("Cancel", role: .cancel) {}
                        } message: {
                            Text("Anchored confirmation dialog")
                        }
                    Button("Show Popover") { showPopover = true }
                        .popover(isPresented: $showPopover) {
                            VStack(spacing: 8) {
                                Text("Popover Bubble").font(.headline)
                                Button("Close Popover") { showPopover = false }
                            }
                            .padding(16)
                            .presentationCompactAdaptation(.popover)
                        }
                    Menu("Open Menu") {
                        Button("First Item") { lastEvent = "Menu 1" }
                        Button("Second Item") { lastEvent = "Menu 2" }
                    }
                    Text("Hold for Context Menu")
                        .padding(.vertical, 6)
                        .contextMenu {
                            Button("Copy") { lastEvent = "Context Copy" }
                            Button("Delete", role: .destructive) { lastEvent = "Context Delete" }
                        }
                }
            }
            .navigationTitle("Modals Bench")
            .sheet(isPresented: $showDetentSheet) {
                DetentSheetContent(title: "Detent Sheet")
                    .presentationDetents([.medium, .large])
            }
            .sheet(isPresented: $showLockedSheet) {
                DetentSheetContent(title: "Locked Sheet")
                    .presentationDetents([.medium, .large])
                    .interactiveDismissDisabled(true)
            }
            .fullScreenCover(isPresented: $showCover) {
                CoverBenchContent()
            }
            .alert("Motion Alert", isPresented: $showAlert) {
                Button("Cancel", role: .cancel) {}
                Button("Confirm", role: .destructive) { lastEvent = "Alert Confirmed" }
            } message: {
                Text("Testing iOS 27 alert spring scale and fade.")
            }
        }
    }
}

struct DetentSheetContent: View {
    let title: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                Text(title).font(.title2.bold())
                Text("Drag up/down between detents or past the top edge to test rubber-banding and spring settle.")
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 24)
                Button("Close Sheet") { dismiss() }
                    .buttonStyle(.borderedProminent)
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}

struct CoverBenchContent: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ZStack {
            Color.purple.ignoresSafeArea()
            VStack(spacing: 16) {
                Text("Full Screen Cover").font(.largeTitle.bold()).foregroundStyle(.white)
                Button("Dismiss Cover") { dismiss() }
                    .buttonStyle(.borderedProminent)
                    .tint(.white)
                    .foregroundStyle(.purple)
            }
        }
    }
}

// MARK: - 3. Navigation & Controls Bench

struct NavigationAndControlsTab: View {
    @State private var toggleOn = false
    @State private var seg = 0
    @State private var sliderVal = 0.4
    @State private var pressCount = 0

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 18) {
                    NavigationLink {
                        PushedDetailBench()
                    } label: {
                        HStack {
                            Text("Push Detail Screen")
                                .font(.headline)
                            Spacer()
                            Image(systemName: "chevron.right")
                                .foregroundStyle(.secondary)
                        }
                        .padding(16)
                        .background(Color.blue.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))
                    }
                    .buttonStyle(.plain)

                    Toggle("Animated Switch", isOn: $toggleOn)
                        .padding(14)
                        .background(Color.gray.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))

                    Picker("Segment", selection: $seg) {
                        Text("First").tag(0)
                        Text("Second").tag(1)
                        Text("Third").tag(2)
                    }
                    .pickerStyle(.segmented)

                    Slider(value: $sliderVal, in: 0...1)

                    HStack(spacing: 16) {
                        Button("Prominent Press (\(pressCount))") {
                            pressCount += 1
                        }
                        .buttonStyle(.borderedProminent)

                        Button("Glass Interactive") {
                            pressCount += 1
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .glassEffect(.regular.interactive())
                    }

                    ProgressView()
                }
                .padding(16)
            }
            .navigationTitle("Controls Bench")
        }
    }
}

struct PushedDetailBench: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                Text("Pushed Screen").font(.title.bold())
                Text("Test push slide + parallax, pop animation, and interactive left-edge swipe-back.")
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                Button("Pop Back") { dismiss() }
                    .buttonStyle(.borderedProminent)
            }
            .padding(24)
        }
        .navigationTitle("Detail View")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - 4. Springs, Transitions & Stacked Gestures Bench

struct SpringsAndGesturesTab: View {
    @State private var movedRight = false
    @State private var showTransitionCard = true
    @State private var numericVal = 10
    @State private var springType: SpringKind = .bouncy
    @State private var gestureLog = "Idle"
    @GestureState private var orbDrag = CGSize.zero

    enum SpringKind: String, CaseIterable {
        case `default` = "Default"
        case smooth = "Smooth"
        case snappy = "Snappy"
        case bouncy = "Bouncy"
        case overdamped = "Overdamped"

        var animation: Animation {
            switch self {
            case .default: return .default
            case .smooth: return .smooth
            case .snappy: return .snappy
            case .bouncy: return .bouncy
            case .overdamped: return .spring(duration: 0.5, bounce: -0.5)
            }
        }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 18) {
                    Picker("Spring", selection: $springType) {
                        ForEach(SpringKind.allCases, id: \.self) { k in
                            Text(k.rawValue).tag(k)
                        }
                    }
                    .pickerStyle(.segmented)

                    ZStack(alignment: .leading) {
                        Capsule()
                            .fill(Color.gray.opacity(0.16))
                            .frame(width: 340, height: 52)
                        Circle()
                            .fill(Color.blue)
                            .frame(width: 44, height: 44)
                            .padding(4)
                            .offset(x: movedRight ? 288 : 0)
                    }

                    HStack(spacing: 12) {
                        Button("Animate Puck") {
                            withAnimation(springType.animation) {
                                movedRight.toggle()
                                numericVal += 7
                            }
                        }
                        .buttonStyle(.borderedProminent)

                        Button("Toggle Card") {
                            withAnimation(.bouncy) {
                                showTransitionCard.toggle()
                            }
                        }
                        .buttonStyle(.bordered)
                    }

                    Text("Count: \(numericVal)")
                        .font(.title2.bold())
                        .contentTransition(.numericText())

                    if showTransitionCard {
                        RoundedRectangle(cornerRadius: 16)
                            .fill(Color.purple)
                            .frame(height: 60)
                            .overlay(Text("Transition Card").foregroundStyle(.white).bold())
                            .transition(.scale.combined(with: .opacity))
                    }

                    VStack(spacing: 10) {
                        Text("Gesture: \(gestureLog)")
                            .font(.subheadline)
                        Circle()
                            .fill(Color.orange)
                            .frame(width: 96, height: 96)
                            .overlay(Text("Orb").foregroundStyle(.white).bold())
                            .offset(orbDrag)
                            .gesture(
                                DragGesture()
                                    .updating($orbDrag) { v, s, _ in s = v.translation }
                                    .onEnded { _ in gestureLog = "Drag End" }
                            )
                            .onTapGesture(count: 2) { gestureLog = "Double Tap" }
                            .onTapGesture(count: 1) { gestureLog = "Single Tap" }
                            .onLongPressGesture(minimumDuration: 0.45) { gestureLog = "Long Press" }
                            .animation(.bouncy, value: orbDrag)
                    }
                    .padding(.vertical, 12)
                }
                .padding(16)
            }
            .navigationTitle("Motion Bench")
        }
    }
}

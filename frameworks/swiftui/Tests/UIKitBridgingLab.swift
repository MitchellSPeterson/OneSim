import Foundation
import SwiftUI

private func record(_ event: String) {
    FileHandle.standardError.write(Data((event + "\n").utf8))
}

private struct BridgeValueKey: EnvironmentKey { static let defaultValue = "default" }
private struct BridgeTransactionKey: TransactionKey { static let defaultValue = 0 }
private struct ConfigurationState: UIConfigurationState {}

private final class Coordinator {
    let name: String
    init(_ name: String) {
        self.name = name
        record("coordinator \(name)")
    }
}

private final class IntrinsicView: UIView {
    override var intrinsicContentSize: CGSize { CGSize(width: 31, height: UIView.noIntrinsicMetric) }
}

private struct Box: UIViewRepresentable {
    let name: String
    let value: Int

    func makeCoordinator() -> Coordinator { Coordinator(name) }

    func makeUIView(context: Context) -> IntrinsicView {
        precondition(context.environment[BridgeValueKey.self] == "مرحبا\(value)")
        record("make \(name)")
        return IntrinsicView(frame: CGRect(x: 0, y: 0, width: 100, height: 23))
    }

    func updateUIView(_ view: IntrinsicView, context: Context) {
        precondition(context.coordinator.name == name)
        precondition(context.environment[BridgeValueKey.self] == "مرحبا\(value)")
        var completed = false
        context.animate(changes: { view.frame.size.height = 23 + CGFloat(value) }, completion: { completed = true })
        precondition(completed)
        record("update \(name) \(value) \(context.transaction[BridgeTransactionKey.self])")
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: IntrinsicView, context: Context) -> CGSize? {
        precondition(proposal == .unspecified)
        switch value {
        case 0: return nil
        case 1: return CGSize(width: 0, height: 1_000_000)
        default: return CGSize(width: -5, height: CGFloat.infinity)
        }
    }

    static func dismantleUIView(_ view: IntrinsicView, coordinator: Coordinator) {
        record("remove \(coordinator.name) \(Int(view.frame.height))")
    }
}

private final class SizedController: UIViewController {
    override func viewDidLoad() { record("load controller") }
}

private struct Controller: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> SizedController {
        let controller = SizedController()
        precondition(!controller.isViewLoaded && controller.viewIfLoaded == nil)
        controller.preferredContentSize = CGSize(width: 40, height: 20)
        return controller
    }

    func updateUIViewController(_ controller: SizedController, context: Context) {
        precondition(context.environment[BridgeValueKey.self].hasPrefix("مرحبا"))
        context.animate(changes: { controller.loadViewIfNeeded() })
        precondition(controller.isViewLoaded && controller.viewIfLoaded === controller.view)
    }

    static func dismantleUIViewController(_ controller: SizedController, coordinator: Void) {
        precondition(controller.isViewLoaded)
        record("remove controller")
    }
}

private struct HostedController: UIViewControllerRepresentable {
    let value: Int
    func makeUIViewController(context: Context) -> UIHostingController<Text> {
        UIHostingController(rootView: Text("initial"))
    }
    func updateUIViewController(_ controller: UIHostingController<Text>, context: Context) {
        controller.rootView = Text("Hosted \(value) 👋")
    }
}

private struct ConfiguredView: UIViewRepresentable {
    let value: Int
    func makeUIView(context: Context) -> UIView { UIHostingConfiguration { Text("initial") }.makeContentView() }
    func updateUIView(_ view: UIView, context: Context) {
        let config = UIHostingConfiguration { Text("Configured \(value)") }
            .background { Text("Backdrop") }
            .margins(.horizontal, 7)
            .background(Color.red)
            .margins([.top, .leading], EdgeInsets(top: -1, leading: 13, bottom: 19, trailing: 23))
            .minSize(width: CGFloat(42 + value), height: 29)
        (view as? any UIContentView)?.configuration = config.updated(for: ConfigurationState())
    }
}

private struct TapBridge: UIGestureRecognizerRepresentable {
    let count: Int
    let enabled: Bool
    let touches: Int
    let action: (String) -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> CoordinateSpaceConverter {
        record("tap coordinator")
        return converter
    }

    func makeUIGestureRecognizer(context: Context) -> UITapGestureRecognizer {
        record("tap recognizer")
        return UITapGestureRecognizer()
    }

    func updateUIGestureRecognizer(_ tap: UITapGestureRecognizer, context: Context) {
        precondition(tap.state == .possible)
        tap.numberOfTapsRequired = count
        tap.numberOfTouchesRequired = touches
        tap.isEnabled = enabled
    }

    func handleUIGestureRecognizerAction(_ tap: UITapGestureRecognizer, context: Context) {
        precondition(tap.state == .recognized)
        let local = context.converter.localLocation
        precondition(context.coordinator.localLocation == local)
        precondition(context.converter.location(in: .global) == tap.location(in: nil))
        precondition(context.converter.localVelocity == nil && context.converter.localTranslation == nil)
        let converted = context.converter.convert(globalPoint: CGPoint(x: 99, y: 198))
        action("Tap \(Int(local.x)),\(Int(local.y)) at \(Int(converted.x)),\(Int(converted.y))")
    }
}

struct UIKitBridgingLab: View {
    @State private var value = 0
    @State private var show = true
    @State private var tap = "No tap"

    var body: some View {
        VStack {
            Button("Advance") {
                var transaction = Transaction()
                transaction[BridgeTransactionKey.self] = 17
                withTransaction(transaction) { value += 1 }
            }
            Button("Toggle") { show.toggle() }
            if show {
                ForEach(["A", "B"], id: \.self) { Box(name: $0, value: value) }
                Controller()
                HostedController(value: value)
                ConfiguredView(value: value)
                Text(tap).gesture(TapBridge(count: value == 0 ? 2 : 1, enabled: value != 1, touches: value == 2 ? 2 : 1) { tap = $0 })
            }
        }
        .environment(\.bridgeValue, "مرحبا\(value)")
    }
}

private extension EnvironmentValues {
    var bridgeValue: String {
        get { self[BridgeValueKey.self] }
        set { self[BridgeValueKey.self] = newValue }
    }
}

#if !os(WASI)
import Foundation

@MainActor @preconcurrency
open class UIGestureRecognizer: NSObject {
    public enum State: Int, Sendable {
        case possible, began, changed, ended, cancelled, failed
        public static var recognized: Self { .ended }
    }

    open var isEnabled = true
    open internal(set) var state: State = .possible
    var location = CGPoint.zero
    public func location(in view: UIView?) -> CGPoint {
        guard let view else { return location }
        return CGPoint(x: location.x - view.frame.minX, y: location.y - view.frame.minY)
    }
}

@MainActor @preconcurrency
open class UITapGestureRecognizer: UIGestureRecognizer {
    open var numberOfTapsRequired = 1
    open var numberOfTouchesRequired = 1
}

@MainActor @preconcurrency
public protocol UIGestureRecognizerRepresentable {
    associatedtype UIGestureRecognizerType: UIGestureRecognizer
    associatedtype Coordinator = Void
    typealias Context = UIGestureRecognizerRepresentableContext<Self>
    typealias CoordinateSpaceConverter = UIGestureRecognizerRepresentableCoordinateSpaceConverter

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator
    func makeUIGestureRecognizer(context: Context) -> UIGestureRecognizerType
    func updateUIGestureRecognizer(_ recognizer: UIGestureRecognizerType, context: Context)
    func handleUIGestureRecognizerAction(_ recognizer: UIGestureRecognizerType, context: Context)
}

extension UIGestureRecognizerRepresentable where Coordinator == Void {
    public func makeCoordinator(converter: CoordinateSpaceConverter) {}
}

extension UIGestureRecognizerRepresentable {
    public func updateUIGestureRecognizer(_ recognizer: UIGestureRecognizerType, context: Context) {}
    public func handleUIGestureRecognizerAction(_ recognizer: UIGestureRecognizerType, context: Context) {}
}

public struct UIGestureRecognizerRepresentableContext<Representable: UIGestureRecognizerRepresentable> {
    public let coordinator: Representable.Coordinator
    public let converter: UIGestureRecognizerRepresentableCoordinateSpaceConverter
}

public struct UIGestureRecognizerRepresentableCoordinateSpaceConverter {
    final class Sample {
        var point = CGPoint.zero
        var origin = CGPoint.zero
    }

    let sample = Sample()

    public var localLocation: CGPoint { location(in: .local) }
    public var localVelocity: CGPoint? { velocity(in: .local) }
    public var localTranslation: CGPoint? { translation(in: .local) }

    public func convert(globalPoint: CGPoint, to coordinateSpace: CoordinateSpace = .local) -> CGPoint {
        guard coordinateSpace == .local else { return globalPoint }
        return CGPoint(x: globalPoint.x - sample.origin.x, y: globalPoint.y - sample.origin.y)
    }

    public func location(in coordinateSpace: CoordinateSpace) -> CGPoint {
        convert(globalPoint: sample.point, to: coordinateSpace)
    }
    public func velocity(in coordinateSpace: CoordinateSpace) -> CGPoint? { nil }
    public func translation(in coordinateSpace: CoordinateSpace) -> CGPoint? { nil }
}

private final class _UIKitGestureAttachment<R: UIGestureRecognizerRepresentable> {
    let context: R.Context
    var action: ((R.UIGestureRecognizerType, R.Context) -> Void)?

    init(_ context: R.Context) { self.context = context }
}

private struct _UIKitGestureView<Content: View, R: UIGestureRecognizerRepresentable>: View, _Flattenable {
    let content: Content
    let representable: R
    var body: Never { fatalError("UIKit gestures are evaluated by SwiftUI") }

    func _children(_ path: String) -> [Node] {
        let instance = _bridgeInstance(Self.self, path + "/recognizer") {
            let converter = R.CoordinateSpaceConverter()
            let context = R.Context(coordinator: representable.makeCoordinator(converter: converter), converter: converter)
            return (representable.makeUIGestureRecognizer(context: context), _UIKitGestureAttachment(context), { _, attachment in
                attachment.action = nil
            })
        }
        let attachment = instance.coordinator
        let context = attachment.context
        attachment.action = nil
        representable.updateUIGestureRecognizer(instance.object, context: context)
        let runtime = _Runtime.shared
        let nodes = _modTargets(content, path + "/content")
        guard !runtime.disabled, !runtime.gesturesOff,
              let tap = instance.object as? UITapGestureRecognizer,
              tap.isEnabled, tap.numberOfTapsRequired > 0, tap.numberOfTouchesRequired == 1 else { return nodes }

        attachment.action = representable.handleUIGestureRecognizerAction
        let count = tap.numberOfTapsRequired
        let identity = ".uikit.\(ObjectIdentifier(attachment)).\(count)"
        return _attachGesture(nodes, path, .normal, identity: identity) { key in
            let tapGesture = _TapR(key, count: count) { ($0.origin, $1) }
            return _EndedR(tapGesture) { sample in
                guard let action = attachment.action, tap.isEnabled,
                      tap.numberOfTapsRequired == count, tap.numberOfTouchesRequired == 1 else { return }
                let (origin, point) = sample
                context.converter.sample.origin = origin
                context.converter.sample.point = point
                tap.location = point
                tap.state = .recognized
                action(instance.object, context)
                tap.state = .possible
            }
        }
    }
}

extension View {
    public func gesture(_ representable: some UIGestureRecognizerRepresentable) -> some View {
        _UIKitGestureView(content: self, representable: representable)
    }
}
#endif

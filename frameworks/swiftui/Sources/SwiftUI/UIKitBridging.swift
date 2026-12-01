#if !os(WASI)
import Foundation

/// The guest-side geometry of a UIKit view. Native UIKit drawing and subviews
/// are unavailable in the guest.
@MainActor @preconcurrency
open class UIView: NSObject {
    public static let noIntrinsicMetric: CGFloat = -1

    open var frame: CGRect
    open var intrinsicContentSize: CGSize {
        CGSize(width: Self.noIntrinsicMetric, height: Self.noIntrinsicMetric)
    }

    public override init() { frame = .zero; super.init() }
    public init(frame: CGRect) { self.frame = frame; super.init() }

    var hostedContent: ((String) -> Node)?
}

@MainActor @preconcurrency
open class UIViewController: NSObject {
    private var loadedView: UIView?

    public override init() { super.init() }
    public init?(coder: NSCoder) { super.init() }

    open var view: UIView! {
        get { loadViewIfNeeded(); return loadedView }
        set { loadedView = newValue }
    }

    public var viewIfLoaded: UIView? { loadedView }
    public var isViewLoaded: Bool { loadedView != nil }
    open var preferredContentSize: CGSize = .zero

    open func loadView() { view = UIView() }
    open func viewDidLoad() {}

    public func loadViewIfNeeded() {
        guard loadedView == nil else { return }
        loadView()
        if loadedView != nil { viewDidLoad() }
    }
}

@MainActor @preconcurrency
public protocol UIViewRepresentable: View where Body == Never {
    associatedtype UIViewType: UIView
    associatedtype Coordinator = Void
    typealias Context = UIViewRepresentableContext<Self>
    func makeCoordinator() -> Coordinator
    func makeUIView(context: Context) -> UIViewType
    func updateUIView(_ uiView: UIViewType, context: Context)
    static func dismantleUIView(_ uiView: UIViewType, coordinator: Coordinator)
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIViewType, context: Context) -> CGSize?
}

extension UIViewRepresentable where Coordinator == Void {
    public func makeCoordinator() {}
}

extension UIViewRepresentable {
    public var body: Never { fatalError("UIViewRepresentable is evaluated by SwiftUI") }
    public static func dismantleUIView(_ uiView: UIViewType, coordinator: Coordinator) {}
    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIViewType, context: Context) -> CGSize? { nil }

    func _emitUIKit(_ path: String) -> Node {
        _bindState(self, path)
        let instance = _bridgeInstance(Self.self, path) {
            let context = Context(coordinator: makeCoordinator())
            let view = makeUIView(context: context)
            return (view, context.coordinator, Self.dismantleUIView)
        }
        let context = Context(coordinator: instance.coordinator)
        updateUIView(instance.object, context: context)
        let size = sizeThatFits(.unspecified, uiView: instance.object, context: context)
        return _bridgeView(instance.object, size: size, path: path)
    }
}

@MainActor @preconcurrency
public struct UIViewRepresentableContext<Representable: UIViewRepresentable> {
    public let coordinator: Representable.Coordinator
    public let environment = EnvironmentValues()
    public let transaction = _Runtime.shared.activeTransaction ?? Transaction()

    public func animate(changes: () -> Void, completion: (() -> Void)? = nil) {
        changes()
        completion?()
    }
}

@MainActor @preconcurrency
public protocol UIViewControllerRepresentable: View where Body == Never {
    associatedtype UIViewControllerType: UIViewController
    associatedtype Coordinator = Void
    typealias Context = UIViewControllerRepresentableContext<Self>
    func makeCoordinator() -> Coordinator
    func makeUIViewController(context: Context) -> UIViewControllerType
    func updateUIViewController(_ uiViewController: UIViewControllerType, context: Context)
    static func dismantleUIViewController(_ uiViewController: UIViewControllerType, coordinator: Coordinator)
    func sizeThatFits(_ proposal: ProposedViewSize, uiViewController: UIViewControllerType, context: Context) -> CGSize?
}

extension UIViewControllerRepresentable where Coordinator == Void {
    public func makeCoordinator() {}
}

extension UIViewControllerRepresentable {
    public var body: Never { fatalError("UIViewControllerRepresentable is evaluated by SwiftUI") }
    public static func dismantleUIViewController(_ uiViewController: UIViewControllerType, coordinator: Coordinator) {}
    public func sizeThatFits(_ proposal: ProposedViewSize, uiViewController: UIViewControllerType, context: Context) -> CGSize? { nil }

    func _emitUIKit(_ path: String) -> Node {
        _bindState(self, path)
        let instance = _bridgeInstance(Self.self, path) {
            let context = Context(coordinator: makeCoordinator())
            let controller = makeUIViewController(context: context)
            return (controller, context.coordinator, Self.dismantleUIViewController)
        }
        let context = Context(coordinator: instance.coordinator)
        updateUIViewController(instance.object, context: context)
        let size = sizeThatFits(.unspecified, uiViewController: instance.object, context: context)
        let preferredSize = instance.object.preferredContentSize
        return _bridgeView(instance.object.view, size: size, preferredSize: preferredSize, path: path)
    }
}

@MainActor @preconcurrency
public struct UIViewControllerRepresentableContext<Representable: UIViewControllerRepresentable> {
    public let coordinator: Representable.Coordinator
    public let environment = EnvironmentValues()
    public let transaction = _Runtime.shared.activeTransaction ?? Transaction()

    public func animate(changes: () -> Void, completion: (() -> Void)? = nil) {
        changes()
        completion?()
    }
}

protocol _UIKitBridgeSlot: AnyObject {
    func dismantle()
}

final class _UIKitBridgeInstance<Object, Coordinator>: _UIKitBridgeSlot {
    let object: Object
    let coordinator: Coordinator
    private let teardown: (Object, Coordinator) -> Void

    init(_ object: Object, _ coordinator: Coordinator, _ teardown: @escaping (Object, Coordinator) -> Void) {
        self.object = object
        self.coordinator = coordinator
        self.teardown = teardown
    }

    func dismantle() { teardown(object, coordinator) }
}

func _bridgeInstance<R, Object, Coordinator>(
    _ type: R.Type, _ path: String, make: () -> (Object, Coordinator, (Object, Coordinator) -> Void)
) -> _UIKitBridgeInstance<Object, Coordinator> {
    let runtime = _Runtime.shared
    let key = "\(path)#UIKit.\(ObjectIdentifier(type))"
    runtime.touched.insert(key)
    if let existing = runtime.slots[key] as? _UIKitBridgeInstance<Object, Coordinator> { return existing }
    let (object, coordinator, teardown) = make()
    let instance = _UIKitBridgeInstance(object, coordinator, teardown)
    runtime.slots[key] = instance
    return instance
}

private func _validDimension(_ value: CGFloat?) -> CGFloat? {
    guard let value, value.isFinite, value >= 0 else { return nil }
    return value
}

private func _bridgeView(_ view: UIView?, size: CGSize?, preferredSize: CGSize = .zero, path: String) -> Node {
    let intrinsicSize = view?.intrinsicContentSize
    func dimension(_ axis: KeyPath<CGSize, CGFloat>) -> CGFloat? {
        _validDimension(size?[keyPath: axis])
            ?? _validDimension(preferredSize[keyPath: axis] == 0 ? nil : preferredSize[keyPath: axis])
            ?? _validDimension(intrinsicSize?[keyPath: axis])
            ?? _validDimension(view?.frame.size[keyPath: axis])
    }

    if let hosted = view?.hostedContent {
        let node = hosted(path + "/hosted")
        let width = _validDimension(size?.width).map { Double($0) }
        let height = _validDimension(size?.height).map { Double($0) }
        if width == nil && height == nil { return node }
        return _frame(node, w: width, h: height)
    }
    return _eval(
        Color.clear.frame(width: dimension(\.width) ?? 0, height: dimension(\.height) ?? 0),
        path
    )
}

@MainActor @preconcurrency
open class UIHostingController<Content: View>: UIViewController {
    public var rootView: Content {
        didSet { if isViewLoaded { _Runtime.shared.markDirty() } }
    }

    public init(rootView: Content) { self.rootView = rootView; super.init() }

    public init?(coder: NSCoder, rootView: Content) {
        self.rootView = rootView
        super.init(coder: coder)
    }

    public required override init?(coder: NSCoder) { nil }

    open override func loadView() {
        let container = UIView()
        container.hostedContent = { [weak self] path in
            guard let self else { return ["kind": "empty", "id": path] }
            return _eval(self.rootView, path)
        }
        view = container
    }
}

public protocol UIConfigurationState {}

@MainActor @preconcurrency
public protocol UIContentView: AnyObject {
    var configuration: any UIContentConfiguration { get set }
}

@MainActor @preconcurrency
public protocol UIContentConfiguration {
    func makeContentView() -> any UIView & UIContentView
    func updated(for state: any UIConfigurationState) -> Self
}

private final class _HostingContentView: UIView, UIContentView {
    var configuration: any UIContentConfiguration {
        didSet { _Runtime.shared.markDirty() }
    }

    init(_ configuration: any UIContentConfiguration) {
        self.configuration = configuration
        super.init()
        hostedContent = { [weak self] path in
            (self?.configuration as? any _HostingConfiguration)?._emit(path) ?? ["kind": "empty", "id": path]
        }
    }
}

private protocol _HostingConfiguration {
    func _emit(_ path: String) -> Node
}

public struct UIHostingConfiguration<Content: View, Background: View>: UIContentConfiguration, _HostingConfiguration {
    private let content: Content
    private let backdrop: Background
    private var insets: EdgeInsets
    private var minWidth: CGFloat?
    private var minHeight: CGFloat?

    fileprivate init(content: Content, backdrop: Background, insets: EdgeInsets = .init(), minWidth: CGFloat? = nil, minHeight: CGFloat? = nil) {
        self.content = content
        self.backdrop = backdrop
        self.insets = insets
        self.minWidth = minWidth
        self.minHeight = minHeight
    }

    public func background<B: View>(@ViewBuilder content: () -> B) -> UIHostingConfiguration<Content, B> {
        .init(content: self.content, backdrop: content(), insets: insets, minWidth: minWidth, minHeight: minHeight)
    }

    public func background<S: ShapeStyle>(_ style: S) -> UIHostingConfiguration<Content, _UIHostingConfigurationBackgroundView<S>> {
        background { _UIHostingConfigurationBackgroundView(style: style) }
    }

    public func margins(_ edges: Edge.Set = .all, _ length: CGFloat) -> Self {
        margins(edges, EdgeInsets(top: length, leading: length, bottom: length, trailing: length))
    }

    public func margins(_ edges: Edge.Set = .all, _ insets: EdgeInsets) -> Self {
        var result = self
        if edges.contains(.top), insets.top.isFinite { result.insets.top = insets.top }
        if edges.contains(.leading), insets.leading.isFinite { result.insets.leading = insets.leading }
        if edges.contains(.bottom), insets.bottom.isFinite { result.insets.bottom = insets.bottom }
        if edges.contains(.trailing), insets.trailing.isFinite { result.insets.trailing = insets.trailing }
        return result
    }

    public func minSize(width: CGFloat? = nil, height: CGFloat? = nil) -> Self {
        var result = self
        result.minWidth = _validDimension(width)
        result.minHeight = _validDimension(height)
        return result
    }

    @available(*, deprecated, message: "Please pass one or more parameters.")
    public func minSize() -> Self { self }

    public func makeContentView() -> any UIView & UIContentView { _HostingContentView(self) }

    public func updated(for state: any UIConfigurationState) -> Self { self }

    func _emit(_ path: String) -> Node {
        let padded = content._modified { ["padding": [
            "top": Double(insets.top), "leading": Double(insets.leading),
            "bottom": Double(insets.bottom), "trailing": Double(insets.trailing)
        ]] }
        return _eval(padded.frame(minWidth: minWidth, minHeight: minHeight).background(backdrop), path)
    }
}

extension UIHostingConfiguration where Background == EmptyView {
    public init(@ViewBuilder content: () -> Content) {
        self.init(content: content(), backdrop: EmptyView())
    }
}

public struct _UIHostingConfigurationBackgroundView<Style: ShapeStyle>: View {
    let style: Style
    public var body: some View { Rectangle().fill(style) }
}
#endif

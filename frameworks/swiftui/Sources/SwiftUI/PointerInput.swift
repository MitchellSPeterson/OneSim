#if !os(WASI)
import Foundation
#endif

public enum HoverPhase: Equatable {
    case active(CGPoint)
    case ended
}

public struct HoverEffect: Hashable, Sendable {
    private let style: Int
    public static let automatic = Self(style: 0)
    public static let highlight = Self(style: 1)
    public static let lift = Self(style: 2)
}

private struct _HoverEffectEnabled: EnvironmentKey { static let defaultValue = true }

extension EnvironmentValues {
    public var isHoverEffectEnabled: Bool {
        get { self[_HoverEffectEnabled.self] }
        set { self[_HoverEffectEnabled.self] = newValue }
    }
}

extension View {
    public func onHover(perform action: @escaping (Bool) -> Void) -> some View {
        _SwiftInputView(content: self, register: { _ in .init(hover: action) })
    }

    public func onContinuousHover(coordinateSpace: CoordinateSpace = .local,
                                  perform action: @escaping (HoverPhase) -> Void) -> some View {
        _SwiftInputView(content: self, register: { _ in
            .init(continuousHover: { local, global in
                if let local, let global { action(.active(coordinateSpace == .local ? local : global)) }
                else { action(.ended) }
            })
        })
    }

    public func hoverEffect(_ effect: HoverEffect = .automatic, isEnabled: Bool = true) -> some View {
        self
    }

    public func hoverEffectDisabled(_ disabled: Bool = true) -> some View {
        environment(\.isHoverEffectEnabled, !disabled)
    }
}

public struct PencilHoverPose: Hashable {
    public let location: CGPoint
    public let anchor: UnitPoint
    public let zDistance: CGFloat
    public let altitude: Angle
    public let azimuth: Angle
    public let roll: Angle

    public func hash(into hasher: inout Hasher) {
        hasher.combine(location.x)
        hasher.combine(location.y)
        hasher.combine(anchor)
        hasher.combine(zDistance)
        hasher.combine(altitude)
        hasher.combine(azimuth)
        hasher.combine(roll)
    }

    init?(_ wire: Node?) {
        guard let wire, let location = wire["location"] as? [Any], location.count == 2,
              let anchor = wire["anchor"] as? [Any], anchor.count == 2 else { return nil }
        self.location = CGPoint(x: _f64(location[0]), y: _f64(location[1]))
        self.anchor = UnitPoint(x: _f64(anchor[0]), y: _f64(anchor[1]))
        zDistance = _f64(wire["z_distance"])
        altitude = .radians(_f64(wire["altitude"]))
        azimuth = .radians(_f64(wire["azimuth"]))
        roll = .radians(_f64(wire["roll"]))
    }
}

public struct PencilDoubleTapGestureValue: Hashable {
    public let hoverPose: PencilHoverPose?
}

public struct PencilSqueezeGestureValue: Hashable {
    public let hoverPose: PencilHoverPose?
}

public enum PencilSqueezeGesturePhase: Equatable {
    case active(PencilSqueezeGestureValue)
    case ended(PencilSqueezeGestureValue)
    case failed
}

public struct PencilPreferredAction: Hashable, Sendable {
    private let action: Int
    public static let switchEraser = Self(action: 0)
    public static let switchPrevious = Self(action: 1)
    public static let showColorPalette = Self(action: 2)
    public static let showInkAttributes = Self(action: 3)
    public static let showContextualPalette = Self(action: 4)
    public static let runSystemShortcut = Self(action: 5)
    public static let ignore = Self(action: 6)
}

extension EnvironmentValues {
    public var preferredPencilDoubleTapAction: PencilPreferredAction { .ignore }
    public var preferredPencilSqueezeAction: PencilPreferredAction { .ignore }
}

extension View {
    public func onPencilDoubleTap(perform action: @escaping (PencilDoubleTapGestureValue) -> Void) -> some View {
        _SwiftInputView(content: self, register: { _ in .init(pencilTap: action) })
    }

    public func onPencilSqueeze(perform action: @escaping (PencilSqueezeGesturePhase) -> Void) -> some View {
        _SwiftInputView(content: self, register: { _ in .init(pencilSqueeze: action) })
    }
}

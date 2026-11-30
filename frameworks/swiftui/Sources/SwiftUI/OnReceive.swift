#if canImport(Combine) && !os(WASI)
import Combine
import Foundation

final class _ReceiveLifecycle {
    private final class Receiver {
        let publisher: Any
        var action: (Any) -> Void
        var subscription: AnyCancellable?
        var starting = true
        var active = true

        init(_ publisher: Any, action: @escaping (Any) -> Void) {
            self.publisher = publisher
            self.action = action
        }

        func cancel() {
            active = false
            subscription?.cancel()
            subscription = nil
        }

        func receive(_ value: Any) {
            if Thread.isMainThread && !starting {
                if active { action(value) }
            } else {
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.active else { return }
                    self.action(value)
                }
            }
        }
    }

    private struct Request {
        let matches: (Any) -> Bool
        let action: (Any) -> Void
        let start: () -> Receiver
    }

    private var requests: [String: Request] = [:]
    private var order: [String] = []
    private var receivers: [String: Receiver] = [:]

    func beginEvaluation() {
        requests.removeAll(keepingCapacity: true)
        order.removeAll(keepingCapacity: true)
    }

    func note<P: Publisher>(_ path: String, publisher: P, action: @escaping (P.Output) -> Void) where P.Failure == Never {
        var key = path
        while requests[key] != nil { key += "'" }
        let action: (Any) -> Void = { value in
            if let output = value as? P.Output { action(output) }
        }
        requests[key] = Request(matches: { previous in
            guard let previous = previous as? P else { return false }
            if P.self is AnyObject.Type { return (publisher as AnyObject) === (previous as AnyObject) }
            if let value = publisher as? any Equatable { return equal(value, previous) }
            // Opaque values have no equality or upstream identity. Keep the subscription for this modifier's lifetime.
            return true
        }, action: action, start: {
            let receiver = Receiver(publisher, action: action)
            receiver.subscription = publisher.sink { [weak receiver] value in receiver?.receive(value) }
            receiver.starting = false
            return receiver
        })
        order.append(key)
    }

    func commit() {
        for (key, receiver) in receivers where requests[key]?.matches(receiver.publisher) != true {
            receiver.cancel()
            receivers.removeValue(forKey: key)
        }
        for key in order {
            guard let request = requests[key] else { continue }
            if let receiver = receivers[key] { receiver.action = request.action }
            else { receivers[key] = request.start() }
        }
    }

    func stop() {
        for receiver in receivers.values { receiver.cancel() }
        receivers.removeAll()
    }
}

private func equal<T: Equatable>(_ value: T, _ previous: Any) -> Bool {
    guard let previous = previous as? T else { return false }
    return value == previous
}

private struct _ReceiveView<Content: View, P: Publisher>: View, _Flattenable where P.Failure == Never {
    var body: Never { fatalError() }
    let content: Content
    let publisher: P
    let action: (P.Output) -> Void

    func _children(_ path: String) -> [Node] {
        let rt = _Runtime.shared
        if rt.pageIsActive { rt.asyncLifecycle.receivers.note(path, publisher: publisher, action: action) }
        return SwiftUI._children(content, path)
    }
}

extension View {
    public func onReceive<P: Publisher>(_ publisher: P, perform action: @escaping (P.Output) -> Void) -> some View where P.Failure == Never {
        _ReceiveView(content: self, publisher: publisher, action: action)
    }
}
#endif

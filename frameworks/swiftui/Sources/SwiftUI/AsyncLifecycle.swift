#if !os(WASI)
import Foundation
#if canImport(Combine)
import Combine
#endif

final class _AsyncLifecycle {
    private struct TaskRequest {
        let matches: (Any) -> Bool
        let id: Any
        let start: () -> Task<Void, Never>
    }

    private struct RunningTask {
        let id: Any
        let task: Task<Void, Never>
    }

    private var requests: [String: TaskRequest] = [:]
    private var order: [String] = []
    private var running: [String: RunningTask] = [:]
    private var refreshControls: [String: _RefreshControl] = [:]
    private var visibleRefreshControls: Set<String> = []
    #if canImport(Combine)
    let receivers = _ReceiveLifecycle()
    #endif

    func beginEvaluation() {
        requests.removeAll(keepingCapacity: true)
        order.removeAll(keepingCapacity: true)
        visibleRefreshControls.removeAll(keepingCapacity: true)
        #if canImport(Combine)
        receivers.beginEvaluation()
        #endif
    }

    func noteTask<ID: Equatable>(_ path: String, id: ID, start: @escaping () -> Task<Void, Never>) {
        var key = path
        while requests[key] != nil { key += "'" }
        requests[key] = TaskRequest(matches: { ($0 as? ID) == id }, id: id, start: start)
        order.append(key)
    }

    func commit() {
        for (key, active) in running where requests[key]?.matches(active.id) != true {
            active.task.cancel()
            running.removeValue(forKey: key)
        }
        for key in order where running[key] == nil {
            if let request = requests[key] {
                running[key] = RunningTask(id: request.id, task: request.start())
            }
        }
        for (key, control) in refreshControls where !visibleRefreshControls.contains(key) {
            control.cancel()
            refreshControls.removeValue(forKey: key)
        }
        #if canImport(Combine)
        receivers.commit()
        #endif
        beginEvaluation()
    }

    func stop() {
        for item in running.values { item.task.cancel() }
        running.removeAll()
        for control in refreshControls.values { control.cancel() }
        refreshControls.removeAll()
        #if canImport(Combine)
        receivers.stop()
        #endif
    }

    func refreshControl(at path: String) -> _RefreshControl {
        visibleRefreshControls.insert(path)
        if let control = refreshControls[path] { return control }
        let control = _RefreshControl()
        refreshControls[path] = control
        return control
    }
}

private struct _TaskView<Content: View, ID: Equatable>: View, _Flattenable {
    var body: Never { fatalError() }
    let content: Content
    let id: ID
    let start: () -> Task<Void, Never>

    func _children(_ path: String) -> [Node] {
        let rt = _Runtime.shared
        if rt.pageIsActive { rt.asyncLifecycle.noteTask("\(path)#\(Self.self)", id: id, start: start) }
        return SwiftUI._children(content, path)
    }
}

private enum _NoTaskID { case value }

extension View {
    public func task(name: String? = nil, priority: TaskPriority = .userInitiated, file: String = #fileID, line: Int = #line,
                     @_inheritActorContext _ action: sending @escaping @isolated(any) () async -> Void) -> some View {
        task(id: _NoTaskID.value, name: name, priority: priority, file: file, line: line, action)
    }

    public func task<ID: Equatable>(id: ID, name: String? = nil, priority: TaskPriority = .userInitiated,
                                    file: String = #fileID, line: Int = #line,
                                    @_inheritActorContext _ action: sending @escaping @isolated(any) () async -> Void) -> some View {
        _TaskView(content: self, id: id) {
            #if compiler(>=6.2)
            Task(name: name ?? "View.task @ \(file):\(line)", priority: priority, operation: action)
            #else
            Task(priority: priority, operation: action)
            #endif
        }
    }

    @available(macOS 15.0, iOS 18.0, watchOS 11.0, tvOS 18.0, visionOS 2.0, *)
    public func task(name: String? = nil, executorPreference taskExecutor: any TaskExecutor,
                     priority: TaskPriority = .userInitiated, file: String = #fileID, line: Int = #line,
                     @_inheritActorContext action: sending @escaping @isolated(any) () async -> Void) -> some View {
        task(id: _NoTaskID.value, name: name, executorPreference: taskExecutor, priority: priority, file: file, line: line, action)
    }

    @available(macOS 15.0, iOS 18.0, watchOS 11.0, tvOS 18.0, visionOS 2.0, *)
    public func task<ID: Equatable>(id: ID, name: String? = nil, executorPreference taskExecutor: any TaskExecutor,
                                    priority: TaskPriority = .userInitiated, file: String = #fileID, line: Int = #line,
                                    @_inheritActorContext _ action: sending @escaping @isolated(any) () async -> Void) -> some View {
        _TaskView(content: self, id: id) {
            #if compiler(>=6.2)
            Task(name: name ?? "View.task @ \(file):\(line)", executorPreference: taskExecutor, priority: priority) { await action() }
            #else
            Task(executorPreference: taskExecutor, priority: priority) { await action() }
            #endif
        }
    }
}

public struct RefreshAction: Sendable {
    fileprivate let action: @Sendable @isolated(any) () async -> Void

    public func callAsFunction() async { await action() }
}

private struct _RefreshKey: EnvironmentKey {
    static let defaultValue: RefreshAction? = nil
}

extension EnvironmentValues {
    public var refresh: RefreshAction? { self[_RefreshKey.self] }
}

extension View {
    public func refreshable(@_inheritActorContext action: @escaping @Sendable @isolated(any) () async -> Void) -> some View {
        _CtxView(content: self) { rt in
            let key = ObjectIdentifier(_RefreshKey.self)
            rt.envObjects[key] = RefreshAction(action: action)
            rt.envLocal.insert(key)
        }
    }
}

final class _RefreshControl {
    private var task: Task<Void, Never>?
    var isRefreshing: Bool { task != nil }

    func begin(_ action: RefreshAction) {
        guard task == nil else { return }
        let rt = _Runtime.shared
        task = Task { @MainActor in
            await action()
            self.task = nil
            rt.markDirty()
        }
        rt.markDirty()
    }

    func cancel() { task?.cancel() }
}

func _withRefreshControl(_ node: Node, at path: String) -> Node {
    let rt = _Runtime.shared
    guard rt.pageIsActive, let refresh = EnvironmentValues().refresh else { return node }
    let control = rt.asyncLifecycle.refreshControl(at: path)
    let action = rt.disabled ? nil : rt.registerAction { control.begin(refresh) }
    var refreshMod: Node = ["refreshing": control.isRefreshing]
    if let action { refreshMod["action"] = action }
    var node = node
    node["modifiers"] = ((node["modifiers"] as? [Node]) ?? []) + [["scrollRefresh": refreshMod]]
    return node
}
#endif

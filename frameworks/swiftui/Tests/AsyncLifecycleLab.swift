import Combine
import Foundation
import SwiftUI

private final class LabExecutor: TaskExecutor {
    private let queue = DispatchQueue(label: "AsyncLifecycleLab.executor")

    func enqueue(_ job: consuming ExecutorJob) {
        let job = UnownedJob(job)
        queue.async { job.runSynchronously(on: self.asUnownedTaskExecutor()) }
    }

    @concurrent func verify() async {
        dispatchPrecondition(condition: .onQueue(queue))
    }
}

private let executor = LabExecutor()

private struct RefreshReader: View {
    @Environment(\.refresh) private var refresh
    let label: String
    let request: Int

    var body: some View {
        Text("\(label): \(refresh != nil)")
            .task(id: request) {
                if request > 0 { await refresh?() }
            }
    }
}

struct AsyncLifecycleLab: View {
    @State private var shown = true
    @State private var id: Int? = nil
    @State private var counter = 0
    @State private var events: [String] = []
    @State private var refreshRequest = 0
    @State private var useSecond = false
    @State private var first = PassthroughSubject<String?, Never>()
    @State private var second = PassthroughSubject<String?, Never>()
    @State private var appeared = PassthroughSubject<Void, Never>()
    @State private var erasedFirst = CurrentValueSubject<String, Never>("initial")
    @State private var erasedSecond = CurrentValueSubject<String, Never>("replacement")

    var body: some View {
        let currentID = id
        VStack {
            Text("Events: \(events.joined(separator: "|"))")
            RefreshReader(label: "Outside", request: 0)
            Button("Increment") { counter += 1 }
            Button("Hide or show") { shown.toggle() }
            Button("Change ID") { id = id == nil ? Int.min : Int.max }
            Button("Refresh from environment") { refreshRequest += 1 }
            Button("Replace publisher") { useSecond.toggle() }
            Button("Send first") {
                first.send(nil)
                erasedFirst.send("first-update")
                counter += 1
            }
            Button("Send second") {
                let publisher = second
                let current = erasedSecond
                DispatchQueue.global().async {
                    publisher.send("مرحبا")
                    current.send("live")
                }
            }
            probe(currentID)
        }
        .userActivity("org.onesim.number", element: id) { number, activity in
            activity.title = String(number)
            activity.userInfo = ["name": "μήνυμα", "numbers": [0, -1, number]]
        }
    }

    @ViewBuilder
    private func probe(_ currentID: Int?) -> some View {
        if shown {
            let capture = counter
            let name = currentID.map(String.init) ?? "nil"
            VStack {
                RefreshReader(label: "Inside", request: refreshRequest)
                List { Text("Refresh list") }
                ForEach([useSecond], id: \.self) { useSecond in
                    let current = useSecond ? erasedSecond : erasedFirst
                    Text("Current publisher")
                        .onReceive(current.map { $0 }.eraseToAnyPublisher()) { value in
                            events.append("erased:\(value):\(capture)")
                        }
                }
            }
            .refreshable { @MainActor in
                events.append("refresh-start")
                do {
                    try await Task.sleep(for: .milliseconds(300))
                    events.append("refresh-end")
                } catch {
                    events.append("refresh-cancel")
                }
            }
            .task {
                MainActor.assertIsolated()
                events.append("plain")
            }
            .task(id: currentID, name: "ID probe", priority: .low, file: "Guest", line: 23) { @MainActor in
                let priority = Task.currentPriority == .low ? "low" : "unexpected"
                events.append("start:\(name):\(priority)")
                do { try await Task.sleep(for: .seconds(3600)) }
                catch { events.append("cancel:\(name)") }
            }
            .task(name: "Preferred executor", executorPreference: executor) {
                await executor.verify()
                events.append("executor")
            }
            .task(id: currentID, executorPreference: executor, priority: .high) {
                await executor.verify()
                events.append("executor:\(name)")
            }
            .onChange(of: currentID, initial: true) { old, new in
                events.append("pair:\(old.map(String.init) ?? "nil"):\(new.map(String.init) ?? "nil")")
            }
            .onChange(of: counter) { events.append("counter:\(capture)") }
            .onChange(of: currentID, perform: { new in events.append("legacy:\(new.map(String.init) ?? "nil")") })
            .onReceive(useSecond ? second : first) { value in
                events.append("receive:\(value ?? "nil"):\(capture)")
            }
            .onReceive(Just("start")) { events.append("just:\($0)") }
            .onReceive(appeared) { _ in events.append("appeared") }
            .onAppear { appeared.send() }
            .userActivity("org.onesim.visible") { activity in
                activity.title = "Visible"
                activity.targetContentIdentifier = "entry/مرحبا"
            }
            .onContinueUserActivity("org.onesim.visible") { activity in
                events.append("continued:\(activity.title ?? ""):\(activity.userInfo?["greeting"] as? String ?? "")")
            }
            .onContinueUserActivity("org.onesim.visible") { _ in events.append("second-handler") }
        }
    }
}

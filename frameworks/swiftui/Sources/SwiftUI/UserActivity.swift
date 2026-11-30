#if canImport(Darwin) && !os(WASI)
import Foundation

final class _UserActivityLifecycle {
    private struct Request {
        let type: String
        let update: (NSUserActivity) -> Void
    }

    private struct Advertisement {
        let activity: NSUserActivity
        let attributes: NSDictionary
    }

    private var requests: [String: Request] = [:]
    private var order: [String] = []
    private var advertised: [String: Advertisement] = [:]
    var continuations: [String: [(NSUserActivity) -> Void]] = [:]

    func beginEvaluation() {
        requests.removeAll(keepingCapacity: true)
        order.removeAll(keepingCapacity: true)
        continuations.removeAll(keepingCapacity: true)
    }

    func note(_ path: String, type: String, update: @escaping (NSUserActivity) -> Void) {
        var key = path
        while requests[key] != nil { key += "'" }
        requests[key] = Request(type: type, update: update)
        order.append(key)
    }

    func commit() {
        for key in advertised.keys.sorted() {
            guard let previous = advertised[key], previous.activity.activityType != requests[key]?.type else { continue }
            advertised.removeValue(forKey: key)
            report(key, type: previous.activity.activityType, attributes: nil)
        }
        for key in order {
            guard let request = requests[key] else { continue }
            let previous = advertised[key]
            let activity = previous?.activity ?? NSUserActivity(activityType: request.type)
            request.update(activity)
            let attributes = activity._onesimAttributes
            if previous?.attributes != attributes as NSDictionary {
                advertised[key] = Advertisement(activity: activity, attributes: attributes as NSDictionary)
                report(key, type: request.type, attributes: attributes)
            }
        }
        order.removeAll(keepingCapacity: true)
        requests.removeAll(keepingCapacity: true)
    }

    private func report(_ id: String, type: String, attributes: Node?) {
        var detail: Node = ["id": id, "activityType": type, "active": attributes != nil]
        if let attributes { detail["attributes"] = attributes }
        _send(["type": "event", "name": "user_activity.changed", "detail": detail])
    }

    func deliver(type: String, attributes: Node) {
        guard let handlers = continuations[type] else { return }
        let activity = NSUserActivity(activityType: type)
        activity.title = attributes["title"] as? String
        activity.userInfo = attributes["userInfo"] as? [String: Any]
        activity.webpageURL = (attributes["webpageURL"] as? String).flatMap { URL(string: $0) }
        activity.referrerURL = (attributes["referrerURL"] as? String).flatMap { URL(string: $0) }
        activity.targetContentIdentifier = attributes["targetContentIdentifier"] as? String
        activity.persistentIdentifier = attributes["persistentIdentifier"] as? String
        activity.requiredUserInfoKeys = (attributes["requiredUserInfoKeys"] as? [String]).map(Set.init)
        if let value = attributes["eligibleForHandoff"] as? Bool { activity.isEligibleForHandoff = value }
        if let value = attributes["eligibleForSearch"] as? Bool { activity.isEligibleForSearch = value }
        if let value = attributes["eligibleForPublicIndexing"] as? Bool { activity.isEligibleForPublicIndexing = value }
        if let value = attributes["needsSave"] as? Bool { activity.needsSave = value }
        for handler in handlers { handler(activity) }
    }
}

private extension NSUserActivity {
    var _onesimAttributes: Node {
        var attributes: Node = [
            "eligibleForHandoff": isEligibleForHandoff,
            "eligibleForSearch": isEligibleForSearch,
            "eligibleForPublicIndexing": isEligibleForPublicIndexing,
            "needsSave": needsSave,
        ]
        attributes["title"] = title
        attributes["webpageURL"] = webpageURL?.absoluteString
        attributes["referrerURL"] = referrerURL?.absoluteString
        attributes["targetContentIdentifier"] = targetContentIdentifier
        attributes["persistentIdentifier"] = persistentIdentifier
        attributes["requiredUserInfoKeys"] = requiredUserInfoKeys?.sorted()
        if let userInfo, JSONSerialization.isValidJSONObject(userInfo) { attributes["userInfo"] = userInfo }
        return attributes
    }
}

private struct _UserActivityView<Content: View>: View, _Flattenable {
    var body: Never { fatalError() }
    let content: Content
    let type: String
    var update: ((NSUserActivity) -> Void)?
    var continuation: ((NSUserActivity) -> Void)?

    func _children(_ path: String) -> [Node] {
        let rt = _Runtime.shared
        if rt.pageIsActive && !type.isEmpty {
            if let update { rt.userActivities.note(path, type: type, update: update) }
            if let continuation { rt.userActivities.continuations[type, default: []].append(continuation) }
        }
        return SwiftUI._children(content, path)
    }
}

extension View {
    public func userActivity(_ activityType: String, isActive: Bool = true,
                             _ update: @escaping (NSUserActivity) -> Void) -> some View {
        _UserActivityView(content: self, type: activityType, update: isActive ? update : nil)
    }

    public func userActivity<P>(_ activityType: String, element: P?,
                                _ update: @escaping (P, NSUserActivity) -> Void) -> some View {
        _UserActivityView(content: self, type: activityType, update: element.map { value in { update(value, $0) } })
    }

    public func onContinueUserActivity(_ activityType: String, perform action: @escaping (NSUserActivity) -> Void) -> some View {
        _UserActivityView(content: self, type: activityType, continuation: action)
    }
}
#endif

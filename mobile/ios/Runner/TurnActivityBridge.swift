import ActivityKit
import Flutter
import UIKit

@available(iOS 16.2, *)
@MainActor
final class TurnActivityBridge {
  static let shared = TurnActivityBridge()
  private var watchedID: String?
  private var tokenTask: Task<Void, Never>?
  private var sentToken: String?

  func sync(_ args: [String: Any], channel: FlutterMethodChannel) async throws {
    guard let owner = args["owner"] as? String else { return }
    let active = Activity<TurnAttributes>.activities
    let turn = args["turn"] as? String
    let phase = args["phase"] as? String
    let current = active.first { $0.attributes.owner == owner && $0.attributes.turn == turn
      && $0.attributes.device == (args["device"] as? String) && $0.attributes.chat == (args["chat"] as? String) }
    let mayStart = args["allowStart"] as? Bool == true && UIApplication.shared.applicationState == .active
    for other in active where other.id != current?.id && ((phase == "running" && mayStart) || (turn == nil && other.attributes.owner == owner)) {
      await other.end(nil, dismissalPolicy: .immediate)
    }
    if current?.id != watchedID {
      tokenTask?.cancel()
      watchedID = nil
      sentToken = nil
    }
    guard let phase, let turn, let chat = args["chat"] as? String, let device = args["device"] as? String,
          let started = args["started"] as? NSNumber, let updated = args["updated"] as? NSNumber,
          let title = args["title"] as? String, let preview = args["preview"] as? String,
          ActivityAuthorizationInfo().areActivitiesEnabled else { return }
    let state = TurnAttributes.ContentState(phase: phase, preview: preview)
    if state.terminal {
      if let current {
        await current.end(ActivityContent(state: state, staleDate: nil),
                          dismissalPolicy: .after(Date().addingTimeInterval(300)))
      }
      return
    }
    let content = ActivityContent(state: state, staleDate: Date(timeIntervalSince1970: updated.doubleValue / 1000 + 100))
    let activity: Activity<TurnAttributes>
    if let current {
      activity = current
      await activity.update(content)
    } else {
      guard phase == "running" && mayStart else { return }
      // Respect a system end or a user dismissal even across process restarts.
      let key = [owner, device, chat, turn]
      guard UserDefaults.standard.stringArray(forKey: "lastTurnActivity") != key else { return }
      let photo = (args["avatar"] as? FlutterStandardTypedData)?.data
      var attributes = TurnAttributes(owner: owner, device: device, chat: chat, turn: turn,
                                      title: title, started: Date(timeIntervalSince1970: started.doubleValue / 1000),
                                      avatar: photo.flatMap { $0.count <= 1400 ? $0 : nil })
      // Leave room for the content state, APNs keys and future public preview text.
      if try JSONEncoder().encode(attributes).count > 3000 {
        attributes = TurnAttributes(owner: owner, device: device, chat: chat, turn: turn,
                                    title: title, started: attributes.started, avatar: nil)
      }
      activity = try Activity.request(attributes: attributes, content: content, pushType: .token)
      UserDefaults.standard.set(key, forKey: "lastTurnActivity")
    }
    func publish(_ bytes: Data) {
      let token = bytes.map { String(format: "%02x", $0) }.joined()
      guard watchedID == activity.id, token != sentToken else { return }
      sentToken = token
      channel.invokeMethod("token", arguments: ["owner": owner, "device": device, "chat": chat,
                                               "turn": turn, "token": token]) { result in
        if (result as? Bool) != true && self.watchedID == activity.id && self.sentToken == token { self.sentToken = nil }
      }
    }
    if watchedID != activity.id {
      watchedID = activity.id
      tokenTask = Task {
        for await bytes in activity.pushTokenUpdates {
          guard !Task.isCancelled else { break }
          publish(bytes)
        }
      }
    }
    if let token = activity.pushToken { publish(token) }
  }
}

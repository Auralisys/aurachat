import ActivityKit
import Foundation

@available(iOS 16.2, *)
struct TurnAttributes: ActivityAttributes {
  struct ContentState: Codable, Hashable {
    let phase: String
    let preview: String
    var terminal: Bool { ["completed", "cancelled", "failed"].contains(phase) }
    var label: String {
      switch phase {
      case "completed": return "Completata"
      case "cancelled": return "Interrotta"
      case "failed": return "Terminata con errore"
      case "stale": return "In attesa di aggiornamenti"
      default: return "AuraChat al lavoro"
      }
    }
    var icon: String {
      switch phase {
      case "completed": return "checkmark.circle"
      case "cancelled": return "stop.circle"
      case "failed": return "exclamationmark.circle"
      case "stale": return "clock"
      default: return "ellipsis"
      }
    }
  }
  let owner: String
  let device: String
  let chat: String
  let turn: String
  let title: String
  let started: Date
  let avatar: Data?
  var chatURL: URL? {
    var url = URLComponents()
    url.scheme = "aurachat"
    url.host = "turn"
    url.queryItems = [URLQueryItem(name: "uid", value: owner), URLQueryItem(name: "device_id", value: device),
                      URLQueryItem(name: "conversation_id", value: chat)]
    return url.url
  }
}

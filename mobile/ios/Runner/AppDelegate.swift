import Flutter
import UIKit
import UserNotifications
import FirebaseCore
import FirebaseMessaging
import flutter_local_notifications

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    let result = super.application(application, didFinishLaunchingWithOptions: launchOptions)
    // flutter_local_notifications riceve le notifiche tramite l'app delegate.
    UNUserNotificationCenter.current().delegate = self as? UNUserNotificationCenterDelegate
    return result
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    let channel = FlutterMethodChannel(name: "dev.aurachat/turn_activity",
                                       binaryMessenger: engineBridge.applicationRegistrar.messenger())
    channel.setMethodCallHandler { call, result in
      guard call.method == "sync", let args = call.arguments as? [String: Any] else {
        result(FlutterMethodNotImplemented); return
      }
      guard #available(iOS 16.2, *) else { result(nil); return }
      Task { @MainActor in
        do {
          try await TurnActivityBridge.shared.sync(args, channel: channel)
          result(nil)
        } catch {
          result(FlutterError(code: "turn_activity", message: error.localizedDescription, details: nil))
        }
      }
    }
    // The «Rispondi» action of agent notices runs in a background isolate.
    FlutterLocalNotificationsPlugin.setPluginRegistrantCallback { registry in
      GeneratedPluginRegistrant.register(with: registry)
    }
  }

  override func application(
    _ application: UIApplication,
    didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
  ) {
    // Same explicit APNs mapping used by the working Nuifit native runner.
    if FirebaseApp.app() != nil {
      Messaging.messaging().apnsToken = deviceToken
    }
    super.application(application, didRegisterForRemoteNotificationsWithDeviceToken: deviceToken)
  }
}

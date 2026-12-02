/// Android conversation shortcuts: a notification whose `shortcutId` names a
/// long-lived shortcut with a `Person` is a conversation (avatar and name in
/// the header, «Conversazioni» section, priority and bubbles), like chat apps.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

const _channel = MethodChannel('dev.aurachat/agent_shortcuts');

/// Publishes (or refreshes) the conversation shortcut [id] for [name].
/// Opening it delivers [payload] like a tap on the app's notifications.
/// Returns false where shortcuts are unavailable (not Android, Android < 7.1
/// or no plugin in this isolate); the notification then stays a plain
/// messaging notification.
Future<bool> pushConversationShortcut({
  required String id,
  required String name,
  required String personKey,
  required Uint8List icon,
  required String payload,
  required int notificationId,
}) async {
  if (defaultTargetPlatform != TargetPlatform.android) return false;
  try {
    return await _channel.invokeMethod<bool>('push', {
          'id': id,
          'name': name,
          'personKey': personKey,
          'icon': icon,
          'payload': payload,
          'notificationId': notificationId,
        }) ??
        false;
  } on MissingPluginException {
    return false;
  } on PlatformException {
    return false;
  }
}

/// Removes every conversation shortcut, e.g. after signing out.
Future<void> removeConversationShortcuts() async {
  if (defaultTargetPlatform != TargetPlatform.android) return;
  try {
    await _channel.invokeMethod<void>('removeAll');
  } on MissingPluginException {
    return;
  } on PlatformException {
    return;
  }
}

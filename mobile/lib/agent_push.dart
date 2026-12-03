/// Super agents pushes (contracts §4.6, plan §7). Android receives them
/// data-only and draws a conversation notification: the agent is the
/// `Person` (name + avatar), notices of one chat stack in one notification
/// and «Rispondi» sends the reply to the PC. iOS receives an APNs alert;
/// the app draws the foreground ones with the same thread and subtitle.
library;

import 'dart:convert';
import 'dart:async';
import 'dart:io';

import 'package:agent_shortcuts/agent_shortcuts.dart';
import 'package:cloud_firestore/cloud_firestore.dart';
import 'package:firebase_auth/firebase_auth.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

import 'agent_avatar.dart';
import 'agent_photo.dart';

const agentChannel = AndroidNotificationChannel(
  'aurachat_agents',
  'Messaggi degli agenti',
  description: 'Messaggi, domande e rapporti dei Super agents',
  importance: Importance.high,
);

const agentReplyAction = 'agent_reply';
const agentReplyCategory = 'agent_reply';

/// Messages kept in one agent conversation notification.
const agentNotificationMessages = 6;

/// FNV-1a, 31 bits. Notification ids must match across isolates: the
/// background handler draws and the reply handler updates the same one,
/// and `String.hashCode` is not stable between them.
int stableNotificationId(String text) {
  var hash = 0x811c9dc5;
  for (final byte in utf8.encode(text)) {
    hash = ((hash ^ byte) * 0x01000193) & 0xffffffff;
  }
  return hash & 0x7fffffff;
}

bool _validId(Object? value) =>
    value is String &&
    value.isNotEmpty &&
    value.length <= 1500 &&
    !value.contains('/') &&
    value != '.' &&
    value != '..';

class AgentPush {
  const AgentPush({
    required this.uid,
    required this.eventId,
    required this.kind,
    required this.agentId,
    required this.name,
    required this.body,
    required this.conversation,
    this.device = '',
    this.avatarText = '',
    this.avatarColor = '',
    this.avatarUrl = '',
    this.via = '',
    this.createdAt,
  });

  final String uid, eventId, kind, agentId, name, body, conversation, device;
  final String avatarText, avatarColor, avatarUrl, via;
  final int? createdAt;

  /// The data of `functions/payload.js::agentPayload`; null for any other
  /// push or a malformed one.
  static AgentPush? fromData(Map<String, dynamic> data) {
    String text(String key) => data[key] is String ? data[key] as String : '';
    final device = text('device_id');
    if (!_validId(data['uid']) ||
        !_validId(data['agent_id']) ||
        !_validId(data['conversation_id']) ||
        device.isNotEmpty && !_validId(device)) {
      return null;
    }
    const kinds = {'message', 'question', 'report', 'blocked'};
    return AgentPush(
      uid: text('uid'),
      eventId: text('event_id'),
      kind: kinds.contains(data['kind']) ? text('kind') : 'message',
      agentId: text('agent_id'),
      name: text('name').trim(),
      body: text('body').trim(),
      conversation: text('conversation_id'),
      device: device,
      avatarText: text('avatar_text'),
      avatarColor: text('avatar_color'),
      avatarUrl: text('avatar_url'),
      via: text('via').trim(),
      createdAt: int.tryParse(text('created_at')),
    );
  }

  String get title => name.isEmpty ? 'Agente' : name;

  String get text => body.isNotEmpty
      ? body
      : switch (kind) {
          'question' => 'Ha una domanda per te.',
          'report' => 'Ha un nuovo rapporto.',
          'blocked' => 'È bloccato e ha bisogno di te.',
          _ => 'Nuovo messaggio.',
        };

  /// The agent who acted for another one (`via` is display text).
  String? get subtitle => via.isEmpty ? null : 'tramite $via';

  AgentLook get look => AgentLook.of({
    'name': title,
    'avatar_text': avatarText,
    'avatar_color': avatarColor,
    'avatar_url': avatarUrl,
  });

  /// One notification per chat: an agent's notices stack in it.
  String get tag => 'agent:$conversation';
  int get notificationId => stableNotificationId(tag);
  String get group => 'agent:$agentId';

  /// The `Person.key`: it also carries the look, because Android returns
  /// earlier messages without their byte-array icons.
  String get personKey => avatarUrl.isEmpty
      ? 'agent:$agentId:$avatarColor:$avatarText'
      : 'agent2:${base64Url.encode(utf8.encode(jsonEncode({'id': agentId, 'avatar_color': avatarColor, 'avatar_text': avatarText, 'avatar_url': avatarUrl})))}';

  AgentPush withAvatar(String url) => AgentPush(
    uid: uid,
    eventId: eventId,
    kind: kind,
    agentId: agentId,
    name: name,
    body: body,
    conversation: conversation,
    device: device,
    avatarText: avatarText,
    avatarColor: avatarColor,
    avatarUrl: url,
    via: via,
    createdAt: createdAt,
  );

  DateTime get time => createdAt == null
      ? DateTime.now()
      : DateTime.fromMillisecondsSinceEpoch(createdAt!);

  /// Read by [NotificationTarget.fromPayload] (tap) and by [agentReply],
  /// which rebuilds the push from it to send and redraw.
  String get payload => jsonEncode({
    'uid': uid,
    'conversation_id': conversation,
    'device_id': device,
    'agent_id': agentId,
    'name': name,
    'avatar_text': avatarText,
    'avatar_color': avatarColor,
    'avatar_url': avatarUrl,
  });

  bool get canReply => device.isNotEmpty;
}

const _me = Person(key: 'me', name: 'Tu');

/// The look of an agent from a [AgentPush.personKey]; null for other keys.
AgentLook? lookFromPersonKey(String? key, String? name) {
  final photo = _photoPerson(key);
  if (photo != null) return AgentLook.of({...photo, 'name': name});
  if (key == null || !key.startsWith('agent:')) return null;
  final parts = key.split(':');
  if (parts.length < 4) return null;
  return AgentLook.of({
    'name': name ?? '',
    'avatar_color': parts[2],
    'avatar_text': parts.sublist(3).join(':'),
  });
}

Map<String, dynamic>? _photoPerson(String? key) {
  if (key == null || !key.startsWith('agent2:')) return null;
  try {
    final data = jsonDecode(utf8.decode(base64Url.decode(key.substring(7))));
    return data is Map<String, dynamic> ? data : null;
  } on FormatException {
    return null;
  }
}

Person agentPerson(
  String key,
  String? name,
  Uint8List Function(AgentLook look) icon,
) {
  final look = lookFromPersonKey(key, name);
  return Person(
    key: key,
    name: name,
    important: true,
    icon: look == null ? null : ByteArrayAndroidIcon(icon(look)),
  );
}

/// The last [agentNotificationMessages] messages, with each agent's icon
/// drawn again from its person key; the user's replies stay the user's.
List<Message> _conversation(
  List<Message> messages,
  Uint8List Function(AgentLook look) icon,
) {
  final people = <String, Person>{};
  final kept = messages.length > agentNotificationMessages
      ? messages.sublist(messages.length - agentNotificationMessages)
      : messages;
  return [
    for (final message in kept)
      Message(message.text, message.timestamp, switch (message.person) {
        Person(key: final key?, :final name) when key != _me.key =>
          people[key] ??= agentPerson(key, name, icon),
        _ => null,
      }),
  ];
}

/// Earlier messages of the chat notification plus [push].
List<Message> agentConversation(
  List<Message> previous,
  AgentPush push, {
  Uint8List Function(AgentLook look) icon = agentAvatarPng,
}) => _conversation([
  ...previous,
  Message(push.text, push.time, Person(key: push.personKey, name: push.title)),
], icon);

/// Earlier messages of the chat notification plus the user's [reply].
List<Message> replyConversation(
  List<Message> previous,
  String reply, {
  Uint8List Function(AgentLook look) icon = agentAvatarPng,
}) => _conversation([...previous, Message(reply, DateTime.now(), null)], icon);

NotificationDetails agentNotificationDetails(
  AgentPush push,
  List<Message> messages, {
  String? shortcutId,
  String? avatarAttachment,
}) {
  final agents = {
    for (final message in messages)
      if (message.person != null)
        switch (_photoPerson(message.person!.key)) {
          {'id': final String id} => 'agent:$id',
          _ => message.person!.key?.split(':').take(2).join(':'),
        },
  };
  return NotificationDetails(
    android: AndroidNotificationDetails(
      agentChannel.id,
      agentChannel.name,
      channelDescription: agentChannel.description,
      importance: Importance.high,
      priority: Priority.high,
      category: AndroidNotificationCategory.message,
      tag: push.tag,
      groupKey: push.group,
      subText: push.subtitle,
      shortcutId: shortcutId,
      styleInformation: MessagingStyleInformation(
        _me,
        conversationTitle: agents.length > 1 ? push.title : null,
        groupConversation: agents.length > 1,
        messages: messages,
      ),
      actions: [
        if (push.canReply)
          AndroidNotificationAction(
            agentReplyAction,
            'Rispondi',
            inputs: [
              AndroidNotificationActionInput(label: 'Scrivi a ${push.title}'),
            ],
            cancelNotification: false,
          ),
      ],
    ),
    iOS: DarwinNotificationDetails(
      threadIdentifier: push.group,
      subtitle: push.subtitle,
      categoryIdentifier: push.canReply ? agentReplyCategory : null,
      attachments: [
        if (avatarAttachment != null)
          DarwinNotificationAttachment(avatarAttachment),
      ],
    ),
  );
}

/// iOS category for the «Rispondi» text action of foreground notices.
final agentDarwinCategory = DarwinNotificationCategory(
  agentReplyCategory,
  actions: [
    DarwinNotificationAction.text(
      agentReplyAction,
      'Rispondi',
      buttonTitle: 'Invia',
      placeholder: 'Scrivi una risposta',
    ),
  ],
);

AndroidFlutterLocalNotificationsPlugin? _android(
  FlutterLocalNotificationsPlugin local,
) => defaultTargetPlatform == TargetPlatform.android
    ? local
          .resolvePlatformSpecificImplementation<
            AndroidFlutterLocalNotificationsPlugin
          >()
    : null;

Future<List<Message>> _shownMessages(
  FlutterLocalNotificationsPlugin local,
  AgentPush push,
) async {
  try {
    final style = await _android(local)?.getActiveNotificationMessagingStyle(
      id: push.notificationId,
      tag: push.tag,
    );
    return style?.messages ?? const [];
  } catch (_) {
    // Android < 6 cannot read active notifications: start a new stack.
    return const [];
  }
}

/// Publishes the chat's conversation shortcut, so Android draws the
/// notification as a conversation (the agent's avatar and name in the
/// header, like a contact) and the user can make the chat a priority
/// conversation. The notification names it only when it exists.
Future<String?> publishAgentShortcut(
  AgentPush push, {
  Uint8List? image,
}) async =>
    await pushConversationShortcut(
      id: push.tag,
      name: push.title,
      personKey: push.personKey,
      icon: image ?? agentAvatarPng(push.look),
      payload: push.payload,
      notificationId: push.notificationId,
    )
    ? push.tag
    : null;

Future<void> showAgentPush(
  FlutterLocalNotificationsPlugin local,
  AgentPush push,
) async {
  await _showAgentNotification(local, push);
}

Future<AgentPush> _withCurrentAvatar(AgentPush push) async {
  if (push.look.imageUrl != null) return push;
  try {
    // Old desktop/outbox payloads have no avatar_url; the synced agent does.
    final agent = await FirebaseFirestore.instance
        .collection('users')
        .doc(push.uid)
        .collection('agents')
        .doc(push.agentId)
        .get()
        .timeout(const Duration(seconds: 2));
    final url = AgentLook.of(agent.data()).imageUrl;
    return url == null ? push : push.withAvatar(url);
  } on FirebaseException catch (error) {
    debugPrint('Notification avatar unavailable: ${error.code}.');
  } on TimeoutException {
    debugPrint('Notification avatar lookup timed out.');
  }
  return push;
}

Future<void> _showAgentNotification(
  FlutterLocalNotificationsPlugin local,
  AgentPush original, {
  String? reply,
}) async {
  bool currentAccount() =>
      FirebaseAuth.instance.currentUser?.uid == original.uid;
  if (!currentAccount()) return;
  final push = await _withCurrentAvatar(original);
  final previous = await _shownMessages(local, push);
  final urls = {
    push.look.imageUrl,
    for (final message in previous)
      lookFromPersonKey(message.person?.key, message.person?.name)?.imageUrl,
  }.nonNulls.toSet();
  final images = <String, Uint8List>{};
  await Future.wait(
    urls.map((url) async {
      final photo = await agentPhoto(url);
      if (photo != null) images[url] = photo;
    }),
  );
  if (!currentAccount()) return;
  Uint8List icon(AgentLook look) =>
      images[look.imageUrl] ?? agentAvatarPng(look);
  final messages = reply == null
      ? agentConversation(previous, push, icon: icon)
      : replyConversation(previous, reply, icon: icon);
  Directory? temp;
  String? attachment;
  try {
    if (defaultTargetPlatform == TargetPlatform.iOS &&
        images[push.look.imageUrl] != null) {
      try {
        temp = await Directory.systemTemp.createTemp('aurachat-avatar-');
        final file = File('${temp.path}${Platform.pathSeparator}avatar.png');
        await file.writeAsBytes(images[push.look.imageUrl]!);
        attachment = file.path;
      } on IOException catch (error) {
        debugPrint(
          'Notification attachment unavailable: ${error.runtimeType}.',
        );
      }
    }
    final shortcut = await publishAgentShortcut(push, image: icon(push.look));
    if (!currentAccount()) return;
    await local.show(
      id: push.notificationId,
      title: push.title,
      body: reply ?? push.text,
      notificationDetails: agentNotificationDetails(
        push,
        messages,
        shortcutId: shortcut,
        avatarAttachment: attachment,
      ),
      payload: push.payload,
    );
  } finally {
    if (temp != null) {
      try {
        await temp.delete(recursive: true);
      } on IOException catch (error) {
        debugPrint('Notification avatar cleanup failed: ${error.runtimeType}.');
      }
    }
  }
}

/// After an inline reply Android keeps a spinner until the notification is
/// updated: add the reply as the user's message.
Future<void> showAgentReply(
  FlutterLocalNotificationsPlugin local,
  AgentPush push,
  String reply,
) async {
  await _showAgentNotification(local, push, reply: reply);
}

/// A «Rispondi» response: the push it answers (enough to send and redraw)
/// and the text, or null.
({AgentPush push, String text})? agentReply(
  String? actionId,
  String? input,
  String? payload,
) {
  final text = input?.trim() ?? '';
  if (actionId != agentReplyAction || text.isEmpty || payload == null) {
    return null;
  }
  try {
    final data = jsonDecode(payload);
    if (data is! Map<String, dynamic>) return null;
    final push = AgentPush.fromData(data);
    if (push == null || !push.canReply) return null;
    return (
      push: push,
      text: text.length > 16000 ? text.substring(0, 16000) : text,
    );
  } on FormatException {
    return null;
  }
}

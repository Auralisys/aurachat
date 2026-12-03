import 'dart:convert';

import 'package:aurachat_mobile/agent_avatar.dart';
import 'package:aurachat_mobile/agent_push.dart';
import 'package:aurachat_mobile/companion.dart';
import 'package:flutter/services.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

/// The data of `functions/payload.js::agentPayload` (FCM data is strings).
const data = <String, dynamic>{
  'uid': 'account-a',
  'event_id': 'e1',
  'kind': 'question',
  'agent_id': 'lia',
  'name': 'Lia',
  'body': 'Posso unire la PR?',
  'avatar_text': 'LI',
  'avatar_color': '#3F7BE0',
  'conversation_id': 'lia-direct',
  'device_id': 'pc-a',
  'via': 'Rodrigo',
  'created_at': '1700000000000',
};

Uint8List fakeIcon(AgentLook look) =>
    Uint8List.fromList(utf8.encode(look.monogram));

void main() {
  test('agent pushes are parsed; any other push is not one', () {
    final push = AgentPush.fromData(data)!;
    expect(push.title, 'Lia');
    expect(push.text, 'Posso unire la PR?');
    expect(push.subtitle, 'tramite Rodrigo');
    expect(push.look.monogram, 'LI');
    expect(push.time, DateTime.fromMillisecondsSinceEpoch(1700000000000));
    expect(push.canReply, isTrue);
    for (final change in <Map<String, dynamic>>[
      {'agent_id': null},
      {'agent_id': ''},
      {'uid': null},
      {'conversation_id': '../x'},
      {'device_id': 'a/b'},
    ]) {
      expect(AgentPush.fromData({...data, ...change}), isNull);
    }
    // A chat push has no `agent_id`.
    expect(
      AgentPush.fromData({
        'uid': 'account-a',
        'conversation_id': 'c',
        'kind': 'chat',
      }),
      isNull,
    );
  });

  test('missing text falls back per kind and to a generic agent', () {
    final push = AgentPush.fromData({
      ...data,
      'name': ' ',
      'body': '',
      'via': '',
      'kind': 'blocked',
      'device_id': '',
      'created_at': 'x',
    })!;
    expect(push.title, 'Agente');
    expect(push.text, contains('bloccato'));
    expect(push.subtitle, isNull);
    expect(push.createdAt, isNull);
    expect(push.canReply, isFalse);
    expect(AgentPush.fromData({...data, 'kind': 'weird'})!.kind, 'message');
  });

  test('one stable notification per chat, grouped per agent', () {
    final push = AgentPush.fromData(data)!;
    expect(push.tag, 'agent:lia-direct');
    expect(push.group, 'agent:lia');
    // FNV-1a test vectors, masked to 31 bits.
    expect(stableNotificationId(''), 0x811c9dc5 & 0x7fffffff);
    expect(stableNotificationId('a'), 0xe40c292c & 0x7fffffff);
    expect(push.notificationId, stableNotificationId('agent:lia-direct'));
  });

  test('the person key restores the look Android drops with the icons', () {
    final push = AgentPush.fromData({...data, 'avatar_text': 'a:b'})!;
    final look = lookFromPersonKey(push.personKey, 'Lia')!;
    expect(look.monogram, 'a:');
    expect(look.colors[1], 0x3F7BE0);
    expect(lookFromPersonKey('me', 'Tu'), isNull);
    expect(lookFromPersonKey(null, null), isNull);
  });

  test('the conversation keeps the last six messages, agents as people', () {
    final push = AgentPush.fromData(data)!;
    var messages = <Message>[];
    for (var i = 0; i < 7; i++) {
      messages = agentConversation(messages, push, icon: fakeIcon);
    }
    messages = replyConversation(messages, 'Sì, unisci', icon: fakeIcon);
    expect(messages, hasLength(agentNotificationMessages));
    expect(messages.last.text, 'Sì, unisci');
    expect(messages.last.person, isNull, reason: 'null person is the user');
    final agent = messages.first.person!;
    expect(agent.key, push.personKey);
    expect(agent.name, 'Lia');
    expect(agent.important, isTrue);
    expect(
      utf8.decode((agent.icon! as ByteArrayAndroidIcon).data),
      'LI',
      reason: 'the icon is redrawn from the key',
    );
  });

  test(
    'avatar URLs survive replies and Android history without splitting identity',
    () {
      const url = 'https://example.invalid/avatar.png?version=2&crop=face';
      final old = AgentPush.fromData(data)!;
      final photo = old.withAvatar(url);
      expect(photo.look.imageUrl, url);
      expect(lookFromPersonKey(photo.personKey, 'Lia')!.imageUrl, url);
      expect(
        agentReply(agentReplyAction, 'ok', photo.payload)!.push.avatarUrl,
        url,
      );
      expect(lookFromPersonKey('agent2:invalid!', 'Lia'), isNull);
      final received = <String?>[];
      final messages = agentConversation(
        agentConversation([], old, icon: fakeIcon),
        photo,
        icon: (look) {
          received.add(look.imageUrl);
          return fakeIcon(look);
        },
      );
      expect(received, [null, url]);
      final details = agentNotificationDetails(
        photo,
        messages,
        avatarAttachment: 'avatar.png',
      );
      expect(
        (details.android!.styleInformation as MessagingStyleInformation)
            .groupConversation,
        isFalse,
      );
      expect(details.iOS!.attachments!.single.filePath, 'avatar.png');
    },
  );

  test('Android shows a MessagingStyle conversation with a reply action', () {
    final push = AgentPush.fromData(data)!;
    final messages = agentConversation(const [], push, icon: fakeIcon);
    final details = agentNotificationDetails(push, messages);
    final android = details.android!;
    expect(android.channelId, agentChannel.id);
    expect(android.tag, 'agent:lia-direct');
    expect(android.groupKey, 'agent:lia');
    expect(android.subText, 'tramite Rodrigo');
    expect(android.category, AndroidNotificationCategory.message);
    final style = android.styleInformation! as MessagingStyleInformation;
    expect(style.person.key, 'me');
    expect(style.groupConversation, isFalse);
    expect(style.messages!.single.person!.name, 'Lia');
    final reply = android.actions!.single;
    expect(reply.id, agentReplyAction);
    expect(reply.inputs.single.label, 'Scrivi a Lia');
    expect(reply.cancelNotification, isFalse);
    expect(details.iOS!.threadIdentifier, 'agent:lia');
    expect(details.iOS!.categoryIdentifier, agentReplyCategory);

    final noDevice = AgentPush.fromData({...data, 'device_id': ''})!;
    final readOnly = agentNotificationDetails(noDevice, messages);
    expect(readOnly.android!.actions, isEmpty);
    expect(readOnly.iOS!.categoryIdentifier, isNull);
  });

  test('two agents in one chat make a group conversation', () {
    final lia = AgentPush.fromData(data)!;
    final rod = AgentPush.fromData({
      ...data,
      'agent_id': 'rod',
      'name': 'Rod',
    })!;
    final messages = agentConversation(
      agentConversation(const [], lia, icon: fakeIcon),
      rod,
      icon: fakeIcon,
    );
    final style =
        agentNotificationDetails(rod, messages).android!.styleInformation!
            as MessagingStyleInformation;
    expect(style.groupConversation, isTrue);
    expect(style.conversationTitle, 'Rod');
  });

  test('the chat gets a conversation shortcut when Android has one', () async {
    final push = AgentPush.fromData(data)!;
    final messages = agentConversation(const [], push, icon: fakeIcon);
    expect(
      agentNotificationDetails(push, messages).android!.shortcutId,
      isNull,
    );
    expect(
      agentNotificationDetails(
        push,
        messages,
        shortcutId: push.tag,
      ).android!.shortcutId,
      'agent:lia-direct',
    );

    TestWidgetsFlutterBinding.ensureInitialized();
    expect(
      await publishAgentShortcut(push),
      isNull,
      reason: 'no plugin (iOS, background without registrant): no shortcut',
    );
    const channel = MethodChannel('dev.aurachat/agent_shortcuts');
    final calls = <MethodCall>[];
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return true;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    expect(await publishAgentShortcut(push), 'agent:lia-direct');
    final args = calls.single.arguments as Map;
    expect(calls.single.method, 'push');
    expect(args['id'], push.tag);
    expect(args['name'], 'Lia');
    expect(args['personKey'], push.personKey);
    expect(args['payload'], push.payload);
    expect(args['notificationId'], push.notificationId);
    expect(
      (args['icon'] as Uint8List).sublist(1, 4),
      utf8.encode('PNG'),
      reason: 'the agent avatar',
    );

    messenger.setMockMethodCallHandler(channel, (call) async => false);
    expect(await publishAgentShortcut(push), isNull);
  });

  test('a reply carries what is needed to send it and redraw', () {
    final push = AgentPush.fromData(data)!;
    final reply = agentReply(agentReplyAction, '  ok  ', push.payload)!;
    expect(reply.text, 'ok');
    expect(reply.push.uid, 'account-a');
    expect(reply.push.device, 'pc-a');
    expect(reply.push.conversation, 'lia-direct');
    expect(reply.push.personKey, push.personKey);
    expect(reply.push.title, 'Lia');
    // The tap payload still routes to the chat.
    final target = NotificationTarget.fromPayload(push.payload)!;
    expect(target.conversation, 'lia-direct');
    expect(target.device, 'pc-a');

    expect(agentReply('other', 'ok', push.payload), isNull);
    expect(agentReply(agentReplyAction, '   ', push.payload), isNull);
    expect(agentReply(agentReplyAction, 'ok', null), isNull);
    expect(agentReply(agentReplyAction, 'ok', 'not json'), isNull);
    final noDevice = AgentPush.fromData({...data, 'device_id': ''})!;
    expect(agentReply(agentReplyAction, 'ok', noDevice.payload), isNull);
    expect(
      agentReply(agentReplyAction, 'x' * 20000, push.payload)!.text.length,
      16000,
    );
  });

  test('an agent push for the open chat is not shown in the foreground', () {
    bool show(Map<String, dynamic> event, String visible) =>
        showForegroundNotification(
          event,
          uid: 'account-a',
          foreground: true,
          visibleConversation: visible,
          visibleDevice: 'pc-a',
        );
    expect(show(data, 'lia-direct'), isFalse);
    expect(show(data, 'other'), isTrue);
    expect(show({...data, 'device_id': 'pc-b'}, 'lia-direct'), isTrue);
  });
}

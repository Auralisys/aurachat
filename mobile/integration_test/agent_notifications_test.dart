import 'package:aurachat_mobile/agent_push.dart';
import 'package:aurachat_mobile/companion.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

// Android device or emulator, offline (airplane mode): draws agent pushes with
// the real plugin exactly as the data-only push handler does and reads them
// back from the system. No Firebase call can succeed and none is needed. The
// runner grants POST_NOTIFICATIONS after install, captures the shade and
// answers «Rispondi» while the test waits for the redrawn notification.
const _replyWait = Duration(seconds: 150);

Future<MessagingStyleInformation?> _style(
  AndroidFlutterLocalNotificationsPlugin android,
  AgentPush push,
) => android.getActiveNotificationMessagingStyle(
  id: push.notificationId,
  tag: push.tag,
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets(
    'agent pushes are conversation notifications with inline reply',
    (tester) async {
      expect(defaultTargetPlatform, TargetPlatform.android);
      final local = FlutterLocalNotificationsPlugin();
      await initializeNotifications(local);
      final android = local
          .resolvePlatformSpecificImplementation<
            AndroidFlutterLocalNotificationsPlugin
          >()!;
      var enabled = false;
      for (var i = 0; i < 240 && !enabled; i++) {
        enabled = await android.areNotificationsEnabled() ?? false;
        if (!enabled) await Future.delayed(const Duration(milliseconds: 500));
      }
      expect(enabled, isTrue, reason: 'POST_NOTIFICATIONS not granted');
      await local.cancelAll();

      final now = DateTime.now().millisecondsSinceEpoch;
      const rodrigo = {
        'uid': 'u1',
        'agent_id': 'rodrigo',
        'name': 'Rodrigo',
        'avatar_text': 'Ro',
        'avatar_color': '#8B3FE0',
        'conversation_id': 'rodrigo-direct',
        'device_id': 'windows-1',
      };
      final greta = AgentPush.fromData({
        'uid': 'u1',
        'event_id': 'e0',
        'kind': 'report',
        'agent_id': 'greta',
        'name': 'Greta',
        'avatar_text': 'Gr',
        'avatar_color': '#2E9E6A',
        'conversation_id': 'site-chat',
        'device_id': 'windows-1',
        'via': 'Rodrigo',
        'body': 'Rapporto: i test del sito sono verdi.',
        'created_at': '${now - 60000}',
      })!;
      final first = AgentPush.fromData({
        ...rodrigo,
        'event_id': 'e1',
        'kind': 'message',
        'body': 'Ho finito la revisione della PR #42.',
        'created_at': '${now - 30000}',
      })!;
      final second = AgentPush.fromData({
        ...rodrigo,
        'event_id': 'e2',
        'kind': 'question',
        'body': 'Faccio il merge adesso o aspetto domani?',
        'created_at': '$now',
      })!;
      await showAgentPush(local, greta);
      await showAgentPush(local, first);
      await showAgentPush(local, second);

      final active = await android.getActiveNotifications();
      final shown = active.where((n) => n.tag == first.tag).toList();
      expect(shown, hasLength(1), reason: 'one notification per chat');
      expect(shown.single.id, first.notificationId);
      expect(shown.single.groupKey, 'agent:rodrigo');
      expect(shown.single.channelId, agentChannel.id);
      final other = active.where((n) => n.tag == greta.tag).toList();
      expect(other, hasLength(1));
      expect(other.single.groupKey, 'agent:greta');

      final style = (await _style(android, first))!;
      expect(style.person.name, 'Tu');
      expect(style.groupConversation, isFalse);
      expect(style.messages!.map((m) => m.text), [first.text, second.text]);
      for (final message in style.messages!) {
        expect(message.person?.name, 'Rodrigo');
        expect(message.person?.key, first.personKey);
      }
      final report = (await _style(android, greta))!;
      expect(report.messages!.single.person?.name, 'Greta');
      expect(report.messages!.single.text, greta.text);

      // The runner taps «Rispondi» on Rodrigo's notification and sends a text.
      // The background isolate cannot send it (no account offline): it must
      // redraw the same notification with the failure as the user's message.
      debugPrint('AGENT_NOTIFICATIONS_READY');
      MessagingStyleInformation? after;
      final deadline = DateTime.now().add(_replyWait);
      while (DateTime.now().isBefore(deadline)) {
        after = await _style(android, first);
        if ((after?.messages?.length ?? 0) > 2) break;
        await Future.delayed(const Duration(milliseconds: 500));
      }
      final messages = after?.messages ?? const <Message>[];
      expect(messages, hasLength(3), reason: 'no reply reached the app');
      expect(messages.take(2).map((m) => m.person?.name), [
        'Rodrigo',
        'Rodrigo',
      ]);
      expect(messages.last.person?.key, isNot(startsWith('agent:')));
      expect(messages.last.text, startsWith('Risposta non inviata'));
      expect(messages.last.text, contains('ok domani'));
      debugPrint('AGENT_NOTIFICATIONS_REPLIED');
      // Leave the redrawn notification on screen for the runner's capture.
      await Future.delayed(const Duration(seconds: 8));
    },
    timeout: const Timeout(Duration(minutes: 5)),
  );
}

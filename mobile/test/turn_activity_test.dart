import 'package:aurachat_mobile/turn_activity.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const run = <String, dynamic>{
    'turn_id': 'turn',
    'started_at': 80000,
    'updated_at': 100000,
    'status': 'running',
    'content': 'Risposta visibile',
    'reasoning': 'Privato',
    'user_content': 'Prompt privato',
  };
  test('only opening a running chat opts this phone in to that turn', () {
    final live = {
      'chat': run,
      'other': {...run, 'turn_id': 'other-turn'},
    };
    (String, String)? follow(String? open, [(String, String)? previous]) =>
        followedActivityTurn(
          previous: previous,
          openChat: open,
          live: live,
          now: 100010,
        );
    expect(follow(null), isNull); // Desktop-only work or phone on the library.
    expect(follow('unrelated'), isNull);
    final followed = follow('chat');
    expect(followed, ('chat', 'turn'));
    expect(follow(null, followed), followed); // Phone locked.
    live['chat'] = {...run, 'status': 'completed'};
    expect(follow(null, followed), followed);
    expect(
      follow('chat'),
      isNull,
    ); // Opening a finished chat isn't a new activity.
    live['chat'] = {...run, 'turn_id': 'next-turn'};
    expect(follow(null, followed), isNull); // No opt-in for the next turn.
    expect(follow('chat'), ('chat', 'next-turn'));
  });

  test(
    'lost signal never means completed; only running exposes reply text',
    () {
      TurnBadge? badge(Map<String, dynamic>? doc, {int now = 100001}) =>
          turnBadge('pc', 'chat', 'Titolo', doc, now: now);
      final running = badge(run)!;
      expect(running.phase, 'running');
      expect(running.preview, run['content']);
      final stale = badge(run, now: 120000)!;
      expect(stale.phase, 'stale');
      expect(stale.preview, isEmpty);
      for (final status in ['completed', 'cancelled', 'failed']) {
        final finalCard = badge({...run, 'status': status})!;
        expect(
          (finalCard.title, finalCard.phase, finalCard.preview),
          ('Titolo', status, ''),
        );
      }
      expect(badge(null), isNull);
      expect(badge({...run, 'status': 'unknown'}), isNull);
    },
  );

  testWidgets(
    'a late heartbeat cannot reopen an ended activity, even on resume',
    (tester) async {
      final messenger = tester.binding.defaultBinaryMessenger;
      final events = <Map>[];
      messenger.setMockMethodCallHandler(TurnActivity.channel, (call) async {
        events.add(call.arguments as Map);
        return null;
      });
      addTearDown(() {
        messenger.setMockMethodCallHandler(TurnActivity.channel, null);
      });
      final activity = TurnActivity(
        'owner',
        (_) async {},
        (error) => fail('$error'),
      );
      TurnBadge badge(String phase, int updated) => turnBadge(
        'pc',
        'chat',
        'Titolo',
        {...run, 'updated_at': updated, 'status': phase},
        now: updated,
      )!;
      for (final (phase, updated) in [
        ('running', 100000),
        ('running', 100050),
        ('failed', 100100),
        ('running', 100200),
      ]) {
        activity.show(
          badge(phase, updated),
          force: updated == 100200,
          allowStart: phase == 'running',
        );
        await tester.pump();
      }
      expect(events.map((e) => e['phase']), ['running', 'failed']);
      expect(events.last['preview'], '');
      expect(events.last['allowStart'], false);
      activity.dispose();
      await tester.pump();
      expect(events.last, {'owner': 'owner'});
    },
    variant: TargetPlatformVariant.only(TargetPlatform.iOS),
  );
}

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:aurachat_mobile/app.dart';
import 'package:aurachat_mobile/companion.dart';

void main() {
  test('reconnects only an offline alias to one online version of the same Windows name', () {
    final devices = <Map<String,dynamic>>[
      {'id':'old','name':'lofio · Ridney','remote_enabled':true,'last_seen':1},
      {'id':'canonical','name':'lofio · RIDNEY','identity_version':2,'remote_enabled':true,'last_seen':100000},
    ];
    expect(onlineDeviceReplacement(devices,'old',100010),'canonical');
    expect(onlineDeviceReplacement(devices,'canonical',100010),isNull);
    expect(onlineDeviceReplacement([...devices, {...devices.last,'id':'ambiguous'}],'old',100010),isNull);
    expect(onlineDeviceReplacement([{...devices.first,'name':'Other PC'},devices.last],'old',100010),isNull);
  });
  test(
    'device liveness expires and chat index preserves project ownership',
    () {
      expect(
        deviceOnline({'last_seen': 1000, 'remote_enabled': true}, 2000),
        isTrue,
      );
      expect(deviceOnline({'last_seen': 1000}, 47000), isFalse);
      final index = chatIndex({
        'conversations': {
          'a': {'title': 'A', 'updated_at': 1},
          'b': {'title': 'B', 'updated_at': 2},
        },
        'projects': {
          'p': {
            'name': 'Project',
            'conversation_ids': ['a'],
          },
        },
      });
      expect(index.first['id'], 'b');
      expect(index.last['project_id'], 'p');
      expect(index.last['project_name'], 'Project');
      expect(index.first['project_id'], isNull);
    },
  );
  test('live turns count only while running and fresh', () {
    const now = 100000;
    expect(
      liveTurnRunning({'status': 'running', 'updated_at': now - 1000}, now),
      isTrue,
    );
    expect(
      liveTurnRunning({'status': 'running', 'updated_at': now - 21000}, now),
      isFalse,
    );
    expect(
      liveTurnRunning({'status': 'completed', 'updated_at': now}, now),
      isFalse,
    );
    expect(liveTurnRunning(null, now), isFalse);
  });
  test('a desktop-started turn shows its image previews until the saved message arrives', () {
    final jpeg = {'name': 'a.jpg', 'mime_type': 'image/jpeg', 'data': 'AAAA'};
    Map<String, dynamic> turn(String text) => {
      'user_content': text,
      'user_message': {'attachments': [jpeg]},
    };
    Map<String, dynamic>? bubble(
      Map<String, dynamic>? turn, {
      List<Map<String, dynamic>> saved = const [],
      bool requested = false,
      String? pending,
    }) => liveUserBubble(turn, saved, requested: requested, pending: pending);

    expect(bubble(turn('Guarda'))!['attachments'], [jpeg]);
    expect(bubble(turn(''))!['attachments'], [jpeg]);
    expect(bubble({'user_content': 'Solo testo'})!['attachments'], isEmpty);
    expect(bubble({'user_content': ''}), isNull);
    expect(bubble(null), isNull);
    // The phone's own pending bubble or the saved message already shows it.
    expect(bubble(turn('Guarda'), requested: true, pending: 'Guarda'), isNull);
    expect(bubble(turn(''), requested: true, pending: ''), isNull);
    expect(
      bubble(turn('Guarda'), saved: [{'role': 'user', 'content': 'Guarda'}]),
      isNull,
    );
    expect(
      bubble(turn(''), saved: [{'role': 'user', 'content': ''}]),
      isNull,
    );
    expect(
      bubble(turn(''), saved: [{'role': 'assistant', 'content': 'Ok'}]),
      isNotNull,
    );
  });
  test('open chats are re-signalled to the desktop at a bounded cadence', () {
    const now = 1000000;
    expect(watchDue(null, now), isTrue);
    expect(watchDue(now - watchIntervalMs + 1, now), isFalse);
    expect(watchDue(now - watchIntervalMs, now), isTrue);
    // Pushes stay enabled 30 minutes after a signal, well beyond the cadence.
    expect(watchIntervalMs * 2, lessThan(30 * 60000));
  });
  testWidgets(
    'login validates empty fields without attempting authentication',
    (tester) async {
      await tester.pumpWidget(const MaterialApp(home: Login()));
      await tester.tap(find.text('Accedi'));
      await tester.pump();
      expect(find.text('Inserisci la tua email'), findsOneWidget);
      expect(find.text('Inserisci la password'), findsOneWidget);
      expect(tester.takeException(), isNull);
    },
  );
}

import 'dart:async';

import 'package:aurachat_mobile/agent_sessions.dart';
import 'package:aurachat_mobile/app.dart';
import 'package:aurachat_mobile/chat_scroll.dart';
import 'package:aurachat_mobile/queued_bubble.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/session_workspace.dart';

List<Json> sessionFixture() {
  final now = DateTime.now();
  int at(int daysAgo, int hour, int minute) => DateTime(
    now.year,
    now.month,
    now.day - daysAgo,
    hour,
    minute,
  ).millisecondsSinceEpoch;
  Json user(int time, String text) => {
    'role': 'user',
    'content': text,
    'created_at': time,
  };
  Json answer(int time, int tokens, {bool close = false}) => {
    'role': 'assistant',
    'content': List.filled(
      4,
      'Ho verificato i documenti di prova. Due righe sono da rivedere; '
      'il resto del riepilogo corrisponde ai dati.',
    ).join('\n\n'),
    'created_at': time,
    'activity': [
      {
        'kind': 'usage',
        'at': time,
        'prompt_tokens': tokens * 3 ~/ 4,
        'completion_tokens': tokens ~/ 4,
        'total_tokens': tokens,
        'cost_usd': tokens / 100000,
        'requests': 1,
      },
      if (close) {'kind': 'session', 'action': 'close'},
    ],
  };
  return [
    user(at(2, 9, 0), 'Controlla le fatture di ottobre'),
    answer(at(2, 9, 2), 1000),
    user(at(1, 10, 0), 'Prepara il report settimanale'),
    answer(at(1, 10, 4), 2000, close: true),
    user(at(1, 15, 0), 'Riprendi dal report'),
    answer(at(1, 15, 5), 3000),
    user(at(0, 0, 40), 'Novità di oggi?'),
    answer(at(0, 0, 41), 500),
  ];
}

void main() => workspaceSessionTests();

void workspaceSessionTests({
  Future<void> Function(WidgetTester, String)? capture,
  Key? previewKey,
}) {
  Future<void> shot(WidgetTester tester, String name) async =>
      capture?.call(tester, 'android-agent-sessions-$name');
  Future<void> menu(WidgetTester tester) async {
    await tester.tap(find.byTooltip('Opzioni chat'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));
  }

  Future<void> dismissMenu(WidgetTester tester) async {
    Navigator.of(tester.element(find.text('Copia conversazione'))).pop();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));
  }

  ChatScrollController scroll(WidgetTester tester) =>
      tester.widget<ConversationList>(find.byType(ConversationList)).controller
          as ChatScrollController;

  testWidgets(
    'only a foreground confirmed direct chat sends its displayed read cursor',
    (tester) async {
      final history = sessionFixture()
          .take(2)
          .indexed
          .map((m) => {...m.$2, 'sequence': m.$1})
          .toList();
      final fixture = SessionWorkspace(history);
      fixture.api.unread = 2;
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await fixture.mount(tester);
      final receipt = fixture.api.controls.single;
      expect(receipt.action, 'agent_mark_read');
      expect(receipt.conversation, 'lia-direct');
      expect(receipt.arguments, {
        'message_count': 2,
        'last_at': history.last['created_at'],
      });
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      fixture.api.updateHistory([
        ...history,
        {...history.last, 'sequence': 2},
      ]);
      await tester.pump();
      expect(fixture.api.controls.length, 1);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
      expect(fixture.api.controls.last.arguments['message_count'], 3);
      await fixture.dispose(tester);
    },
  );

  testWidgets('Workspace shows usage before any session has been folded', (
    tester,
  ) async {
    final fixture = SessionWorkspace(sessionFixture().take(2).toList());
    await fixture.mount(tester, previewKey: previewKey);
    expect(find.byType(SessionCard), findsNothing);
    expect(find.byType(SessionBar), findsNothing);
    expect(find.byType(SessionUsageLabel), findsOneWidget);
    expect(find.text('1k · 0,010\u00a0\$'), findsOneWidget);
    await shot(tester, 'single');
    await tester.tap(find.byType(SessionUsageLabel));
    await tester.pumpAndSettle();
    expect(find.text('Ingresso'), findsOneWidget);
    expect(find.text('750'), findsOneWidget);
    expect(find.text('250'), findsOneWidget);
    await fixture.dispose(tester);
  });

  testWidgets(
    'Workspace opens only one session, returns to its card and closes remotely',
    (tester) async {
      final messages = sessionFixture();
      final fixture = SessionWorkspace(messages);
      await fixture.mount(tester, previewKey: previewKey);
      final list = scroll(tester);
      final sessions = agentSessions(messages);
      expect(find.byType(SessionBar), findsNothing);
      expect(
        tester
            .widget<SessionUsageLabel>(find.byType(SessionUsageLabel))
            .session
            .start,
        6,
      );
      await shot(tester, 'current');

      await tester.fling(
        find.byType(ConversationList),
        const Offset(0, 3000),
        4000,
      );
      await tester.pumpAndSettle();
      expect(list.offset, 0);
      expect(find.byType(SessionCard), findsNWidgets(3));
      await shot(tester, 'cards');
      final card = find.byKey(ValueKey('session-${sessions[2].start}'));
      await tester.tap(card);
      await tester.pumpAndSettle();
      expect(find.byType(SessionCard), findsNothing);
      expect(find.byType(SessionBar), findsOneWidget);
      expect(list.offset, 0);
      expect(find.byKey(const ValueKey('message-4')), findsOneWidget);
      expect(
        find.byKey(const ValueKey('message-6'), skipOffstage: false),
        findsNothing,
      );
      expect(
        tester
            .widget<SessionUsageLabel>(find.byType(SessionUsageLabel))
            .session
            .usage!
            .total,
        3000,
      );
      await shot(tester, 'open');
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsNothing);
      await dismissMenu(tester);

      await tester.tap(find.byType(SessionUsageLabel));
      await tester.pumpAndSettle();
      await shot(tester, 'usage');
      Navigator.of(tester.element(find.text('Ingresso'))).pop();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Torna alla chat'));
      await tester.pumpAndSettle();
      expect(find.byType(SessionBar), findsNothing);
      final header = tester.getBottomLeft(find.byType(AppBar)).dy;
      expect(tester.getTopLeft(card).dy, greaterThanOrEqualTo(header));
      expect(
        tester.getBottomLeft(card).dy,
        lessThanOrEqualTo(tester.getTopLeft(find.byType(AuraComposer)).dy),
      );
      await shot(tester, 'back');

      await tester.tap(card);
      await tester.pumpAndSettle();
      fixture.api.updateHistory([
        ...messages,
        {
          'role': 'user',
          'content': 'Ancora una cosa',
          'created_at': DateTime.now().millisecondsSinceEpoch,
        },
      ]);
      await tester.pumpAndSettle();
      expect(find.byType(SessionBar), findsNothing);
      fixture.api.updateHistory(messages);
      await tester.pumpAndSettle();

      list.jumpTo(0);
      await tester.pumpAndSettle();
      await tester.tap(card);
      await tester.pumpAndSettle();
      fixture.api.updateHistory(messages.take(2).toList());
      await tester.pumpAndSettle();
      expect(find.byType(SessionBar), findsNothing);
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsOneWidget);
      await dismissMenu(tester);
      fixture.api.updateHistory(messages);
      await tester.pumpAndSettle();

      await menu(tester);
      await shot(tester, 'menu');
      await tester.tap(find.text('Chiudi sessione'));
      await tester.pumpAndSettle();
      expect(fixture.api.controls, [
        (
          device: 'fixture-pc',
          conversation: 'lia-direct',
          action: 'close_session',
          arguments: const <String, dynamic>{},
        ),
      ]);
      expect(find.byType(MessageView, skipOffstage: false), findsNothing);
      expect(find.text('0 token'), findsOneWidget);
      list.jumpTo(0);
      await tester.pumpAndSettle();
      expect(find.byType(SessionCard), findsNWidgets(4));
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsNothing);
      await dismissMenu(tester);
      await shot(tester, 'closed');
      await fixture.dispose(tester);
    },
  );

  testWidgets('return restores a card far beyond the first screen of history', (
    tester,
  ) async {
    final today = DateTime.now();
    final messages = <Json>[
      for (var day = 0; day < 40; day++) ...[
        {
          'role': 'user',
          'content': 'Richiesta $day',
          'created_at': DateTime(
            today.year,
            today.month,
            today.day - 40 + day,
            9,
          ).millisecondsSinceEpoch,
        },
        {'role': 'assistant', 'content': 'Risposta $day'},
      ],
    ];
    final fixture = SessionWorkspace(messages);
    await fixture.mount(tester);
    final list = scroll(tester);
    list.jumpTo(0);
    await tester.pumpAndSettle();
    final card = find.byKey(const ValueKey('session-60'));
    await tester.scrollUntilVisible(
      card,
      400,
      scrollable: find.descendant(
        of: find.byType(ConversationList),
        matching: find.byType(Scrollable),
      ),
    );
    await tester.pumpAndSettle();
    // ensureVisible aligns to the viewport, including the floating toolbar.
    await tester.drag(
      find.byType(ConversationList),
      Offset(0, tester.getBottomLeft(find.byType(AppBar)).dy + 32),
    );
    await tester.pumpAndSettle();
    expect(list.offset, greaterThan(1000));
    await tester.tap(card);
    await tester.pumpAndSettle();
    expect(find.byType(SessionBar), findsOneWidget);
    await tester.tap(find.text('Torna alla chat'));
    await tester.pumpAndSettle();
    expect(card, findsOneWidget);
    final header = tester.getBottomLeft(find.byType(AppBar)).dy;
    expect(tester.getTopLeft(card).dy, inInclusiveRange(header, header + 40));
    await fixture.dispose(tester);
  });

  testWidgets(
    'Workspace hides current guidance, queue and close while reading history',
    (tester) async {
      final fixture = SessionWorkspace(sessionFixture());
      await fixture.mount(tester, previewKey: previewKey);
      final now = DateTime.now().millisecondsSinceEpoch;
      fixture.api.updateLive({
        'status': 'running',
        'turn_id': 'fixture-turn',
        'started_at': now,
        'updated_at': now,
        'content': 'Risposta attuale in corso',
        'guidance': [
          {'id': 'guide-1', 'content': 'Guida attuale'},
        ],
      });
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 250));
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsNothing);
      await dismissMenu(tester);

      final composer = tester.widget<AuraComposer>(find.byType(AuraComposer));
      composer.controller.text = 'Messaggio in coda';
      composer.onSend();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      final list = scroll(tester);
      final content = tester.widget<ConversationList>(
        find.byType(ConversationList),
      );
      expect(content.children.whereType<QueuedMessageBubble>(), hasLength(2));
      list.jumpTo(0);
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('session-0')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 250));
      expect(find.byType(SessionBar), findsOneWidget);
      final history = tester.widget<ConversationList>(
        find.byType(ConversationList),
      );
      expect(history.children.whereType<QueuedMessageBubble>(), isEmpty);
      expect(
        history.children.whereType<MessageView>().map(
          (m) => m.message['content'],
        ),
        fixture.api.messages.take(2).map((m) => m['content']),
      );
      await shot(tester, 'isolated');

      await tester.tap(find.text('Torna alla chat'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 250));
      final restored = tester.widget<ConversationList>(
        find.byType(ConversationList),
      );
      expect(restored.children.whereType<QueuedMessageBubble>(), hasLength(2));
      expect(fixture.api.controls, isEmpty);
      await fixture.dispose(tester);
    },
  );

  testWidgets(
    'Workspace does not mark a session closed when the PC rejects it',
    (tester) async {
      final fixture = SessionWorkspace(sessionFixture().take(2).toList());
      fixture.api.closeReply = Completer<Json>();
      await fixture.mount(tester);
      await menu(tester);
      await tester.tap(find.text('Chiudi sessione'));
      await tester.pumpAndSettle();
      fixture.api.closeReply!.completeError(StateError('chat_in_progress'));
      await tester.pumpAndSettle();
      expect(find.byType(SessionCard), findsNothing);
      expect(find.text('1k · 0,010\u00a0\$'), findsOneWidget);
      expect(find.text(remoteError('chat_in_progress')), findsOneWidget);
      expect(find.textContaining('Bad state:'), findsNothing);
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsOneWidget);
      await dismissMenu(tester);
      await fixture.dispose(tester);
    },
  );

  testWidgets('Workspace uses the English session copy on English phones', (
    tester,
  ) async {
    final fixture = SessionWorkspace(sessionFixture());
    await fixture.mount(tester, locale: const Locale('en'));
    scroll(tester).jumpTo(0);
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<SessionUsageLabel>(find.byType(SessionUsageLabel))
          .session
          .title,
      'Today',
    );
    final card = tester.widget<SessionCard>(find.byType(SessionCard).first);
    expect(card.session.meta, '2 messages · 1k · \$0.010');
    await tester.tap(find.byType(SessionCard).first);
    await tester.pumpAndSettle();
    expect(find.text('Back to chat'), findsOneWidget);
    await tester.tap(find.byType(SessionUsageLabel));
    await tester.pumpAndSettle();
    expect(find.text('This session · ${card.session.title}'), findsOneWidget);
    Navigator.of(tester.element(find.text('Input'))).pop();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Back to chat'));
    await tester.pumpAndSettle();
    await menu(tester);
    expect(find.text('Your next message starts a new session'), findsOneWidget);
    await tester.tap(find.text('Close session'));
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<SessionUsageLabel>(find.byType(SessionUsageLabel))
          .session
          .title,
      'New session',
    );
    await tester.tap(find.byType(SessionUsageLabel));
    await tester.pumpAndSettle();
    expect(find.text('No usage recorded for this session.'), findsOneWidget);
    await fixture.dispose(tester);
  });

  testWidgets('Workspace never folds a followed project or training chat', (
    tester,
  ) async {
    for (final id in ['project-chat', 'lia-training']) {
      final fixture = SessionWorkspace(sessionFixture(), id: id);
      await fixture.mount(tester);
      expect(find.byType(SessionUsageLabel), findsNothing);
      expect(find.byType(SessionCard, skipOffstage: false), findsNothing);
      final list = tester.widget<ConversationList>(
        find.byType(ConversationList),
      );
      expect(list.children.whereType<MessageView>(), hasLength(8));
      await menu(tester);
      expect(find.text('Chiudi sessione'), findsNothing);
      await dismissMenu(tester);
      await fixture.dispose(tester);
    }
  });

  testWidgets('a delayed close receipt does not close a newer message', (
    tester,
  ) async {
    final fixture = SessionWorkspace(sessionFixture().take(2).toList());
    fixture.api.closeReply = Completer<Json>();
    await fixture.mount(tester);
    await menu(tester);
    await tester.tap(find.text('Chiudi sessione'));
    await tester.pumpAndSettle();
    fixture.api.updateHistory([
      ...fixture.api.messages,
      {
        'role': 'user',
        'content': 'Nuova richiesta',
        'created_at': DateTime.now().millisecondsSinceEpoch,
      },
    ]);
    await tester.pumpAndSettle();
    fixture.api.closeReply!.complete({});
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<SessionUsageLabel>(find.byType(SessionUsageLabel))
          .session
          .count,
      1,
    );
    await menu(tester);
    expect(find.text('Chiudi sessione'), findsOneWidget);
    await dismissMenu(tester);
    await fixture.dispose(tester);
  });
}

import 'package:aurachat_mobile/agent_sessions.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

DateTime utc(int ms) => DateTime.fromMillisecondsSinceEpoch(ms, isUtc: true);

int at(int month, int day, int hour, [int minute = 0]) =>
    DateTime.utc(2026, month, day, hour, minute).millisecondsSinceEpoch;

Map<String, dynamic> message(
  String role,
  int? time, {
  String content = '',
  List<Map<String, dynamic>> activity = const [],
}) => {
  'role': role,
  'content': content,
  'created_at': ?time,
  'activity': activity,
};

Map<String, dynamic> usage(int tokens, double cost, int time) => {
  'kind': 'usage',
  'at': time,
  'prompt_tokens': tokens * 3 ~/ 4,
  'completion_tokens': tokens ~/ 4,
  'total_tokens': tokens,
  'cost_usd': cost,
};

const close = {'kind': 'session', 'action': 'close'};

/// The desktop scenario of `desktop/tests/agents-sessions.cjs`.
List<Map<String, dynamic>> scenario() => [
  message('user', at(11, 29, 9), content: 'Controlla   le fatture\ndi ottobre'),
  message(
    'assistant',
    at(11, 29, 9, 2),
    activity: [usage(1000, .01, at(11, 29, 9, 2))],
  ),
  message('user', at(11, 30, 10), content: 'Prepara il report'),
  message(
    'assistant',
    at(11, 30, 10, 4),
    activity: [usage(2000, .02, at(11, 30, 10, 4)), close],
  ),
  message('user', at(11, 30, 15), content: 'Riprendi dal report'),
  message(
    'assistant',
    at(11, 30, 15, 5),
    activity: [usage(3000, .03, at(11, 30, 15, 5))],
  ),
  message('user', at(12, 1, 11, 40), content: 'Novità di oggi?'),
  message(
    'assistant',
    at(12, 1, 11, 41),
    activity: [usage(500, .005, at(12, 1, 11, 41))],
  ),
];

final now = at(12, 1, 12);

void main() {
  test('sessions start like sessions::starts_in', () {
    const day = 1772409600000, hour = 3600000;
    List<Map<String, dynamic>> day9({bool closeAt7 = false}) => [
      message('user', day + 10 * hour),
      message('assistant', day + 10 * hour + 60000),
      message('user', day + 24 * hour - 60000),
      message('assistant', day + 24 * hour + 120000),
      message('user', day + 33 * hour),
      message('assistant', day + 33 * hour + 60000),
      message('user', null),
      message('assistant', day + 34 * hour, activity: [if (closeAt7) close]),
      message('user', day + 35 * hour),
    ];
    expect(sessionStarts(day9(), local: utc), [0, 4]);
    expect(sessionStarts(day9(closeAt7: true), local: utc), [0, 4, 8]);
    expect(
      sessionStarts([
        message('user', day + hour),
        message('assistant', day + 2 * hour),
        message('assistant', day + 32 * hour),
        message('user', day + 33 * hour),
      ], local: utc),
      [0, 2],
    );
    final late = [
      message('user', day + 10 * hour),
      message('assistant', day + 23 * hour + 30 * 60000),
    ];
    expect(sessionStarts(late, local: utc), [0]);
    expect(
      sessionStarts(late, local: (ms) => utc(ms + hour)),
      [0, 1],
      reason: 'the local day decides, not UTC',
    );
    expect(sessionStarts(const [], local: utc), isEmpty);
    expect(
      sessionStarts([
        message('user', day),
        message('assistant', day, activity: [close]),
      ], local: utc),
      [0, 2],
      reason: 'a closed last session opens an empty current one',
    );
    expect(
      sessionStarts([
        message('user', day),
        message('assistant', day, activity: [{...close, 'auto': true}]),
      ], local: utc),
      [0],
      reason: 'a session closed by itself keeps its reply until the next message',
    );
  });

  test('a direct chat folds earlier sessions like the desktop', () {
    final sessions = agentSessions(scenario(), local: utc, now: now);
    expect(
      [for (final s in sessions) (s.start, s.end)],
      [(0, 2), (2, 4), (4, 6), (6, 8)],
    );
    expect(
      [for (final s in sessions) s.title],
      [
        '29 novembre',
        '30 novembre · 10:00–10:04',
        '30 novembre · 15:00–15:05',
        'Oggi',
      ],
    );
    expect(sessions[0].meta, '2 messaggi · 1k · 0,010\u00a0\$');
    expect(sessions[0].snippet, 'Controlla le fatture di ottobre');
    expect(usageText(sessions[2].usage), '3k · 0,030\u00a0\$');
    expect(usageText(sessions[3].usage), '500 · 0,0050\u00a0\$');

    // The running turn's own usage is not counted yet.
    final running = agentSessions(
      scenario(),
      local: utc,
      now: now,
      since: at(12, 1, 11, 41),
    );
    expect(running.last.usage, isNull);

    final closed = scenario();
    closed.last = {
      ...closed.last,
      'activity': [...closed.last['activity'], close],
    };
    final afterClose = agentSessions(closed, local: utc, now: now);
    expect(afterClose.map((s) => s.title), [
      '29 novembre',
      '30 novembre · 10:00–10:04',
      '30 novembre · 15:00–15:05',
      'Oggi',
      'Nuova sessione',
    ]);
    expect((afterClose.last.start, afterClose.last.count), (8, 0));
    expect(afterClose.last.usage, isNull);

    final first = agentSessions(scenario().take(2).toList(), now: now).single;
    expect((first.start, first.end), (0, 2));
    expect(first.usage!.total, 1000);
    expect(first.usage!.cost, .01);
  });

  test('another year shows in the title', () {
    final sessions = agentSessions(
      [
        message('user', DateTime.utc(2025, 12, 31, 9).millisecondsSinceEpoch),
        message('user', DateTime.utc(2026, 1, 1, 9).millisecondsSinceEpoch),
      ],
      local: utc,
      now: DateTime.utc(2026, 1, 1, 10).millisecondsSinceEpoch,
    );
    expect(sessions.map((s) => s.title), ['31 dicembre 2025', 'Oggi']);
  });

  test('only an agent\'s own direct chat is split', () {
    expect(isDirectAgentChat({'id': 'a-direct', 'agent_id': 'a'}), isTrue);
    expect(isDirectAgentChat({'id': 'team-1', 'agent_id': 'a'}), isFalse);
    expect(isDirectAgentChat({'id': 'a-direct'}), isFalse);
    expect(isDirectAgentChat(null), isFalse);
  });

  test('usage sums saved turns, without zero or running ones', () {
    final total = sessionUsage([
      {
        'activity': [
          usage(1000, .01, 10),
          {'kind': 'usage', 'at': 11, 'total_tokens': 0},
          {
            'kind': 'usage',
            'at': 12,
            'prompt_tokens': 40,
            'completion_tokens': 10,
            'total_tokens': 50,
            'requests': 2,
          },
        ],
      },
      {
        'activity': [usage(4000, .04, 20)],
      },
    ], since: 20)!;
    expect(
      (total.prompt, total.completion, total.total, total.requests),
      (790, 260, 1050, 2),
    );
    expect(total.cost, closeTo(.01, 1e-12));
    expect(
      sessionUsage([
        {
          'activity': [
            {'kind': 'usage', 'total_tokens': 7},
          ],
        },
      ])!.cost,
      isNull,
    );
    expect(sessionUsage([message('user', 1)]), isNull);
  });

  test('numbers read like the desktop in Italian', () {
    expect(
      [999, 1000, 1500, 12345, 123456, 999950, 2500000].map(formatTokens),
      ['999', '1k', '1,5k', '12,3k', '123k', '1M', '2,5M'],
    );
    expect(exactTokens(12345), '12.345 token');
    expect([0, .01, .005, .1234, 1234.5, .000001].map(formatUsd), [
      '0,00\u00a0\$',
      '0,010\u00a0\$',
      '0,0050\u00a0\$',
      '0,12\u00a0\$',
      '1234,50\u00a0\$',
      '< 0,00001\u00a0\$',
    ]);
  });

  test('an open session closes with a new message of yours', () {
    final messages = scenario();
    final sessions = agentSessions(messages, local: utc, now: now);
    final open = (conversation: 'a-direct', start: 4, users: 4);
    expect(openedSession(open, sessions, 'a-direct', messages)?.start, 4);
    expect(openedSession(open, sessions, 'b-direct', messages), isNull);
    expect(
      openedSession(
        (conversation: 'a-direct', start: 6, users: 4),
        sessions,
        'a-direct',
        messages,
      ),
      isNull,
      reason: 'the current session is not an earlier one',
    );
    expect(
      openedSession(open, sessions, 'a-direct', [
        ...messages,
        message('user', now, content: 'Nuova domanda'),
      ]),
      isNull,
    );
  });

  testWidgets('card opens its session, the bar goes back, usage explains', (
    tester,
  ) async {
    final sessions = agentSessions(scenario(), local: utc, now: now);
    var opened = 0, back = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          appBar: AppBar(
            title: SessionUsageLabel(session: sessions[2]),
            bottom: SessionBar(session: sessions[2], onBack: () => back++),
          ),
          body: SessionCard(session: sessions[0], onOpen: () => opened++),
        ),
      ),
    );
    expect(find.text('Controlla le fatture di ottobre'), findsOneWidget);
    expect(
      find.textContaining('29 novembre   2 messaggi · 1k · 0,010\u00a0\$'),
      findsOneWidget,
    );
    await tester.tap(find.byType(SessionCard));
    await tester.tap(find.text('Torna alla chat'));
    expect((opened, back), (1, 1));
    expect(find.text('30 novembre · 15:00–15:05'), findsOneWidget);
    expect(find.text('2 messaggi · 3k · 0,030\u00a0\$'), findsOneWidget);

    await tester.tap(find.byType(SessionUsageLabel));
    await tester.pumpAndSettle();
    expect(
      find.text('Questa sessione · 30 novembre · 15:00–15:05'),
      findsOneWidget,
    );
    expect(find.text('Ingresso'), findsOneWidget);
    expect(find.text('2,3k'), findsOneWidget);
    expect(
      find.text('Nessun consumo registrato per questa sessione.'),
      findsNothing,
    );
  });

  testWidgets('a session without usage says so', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: const Scaffold(
          body: SessionUsageLabel(
            session: AgentSession(start: 8, end: 8, title: 'Nuova', count: 0),
          ),
        ),
      ),
    );
    expect(find.text('0 token'), findsOneWidget);
    await tester.tap(find.byType(SessionUsageLabel));
    await tester.pumpAndSettle();
    expect(
      find.text('Nessun consumo registrato per questa sessione.'),
      findsOneWidget,
    );
    expect(find.text('—'), findsOneWidget);
  });
}

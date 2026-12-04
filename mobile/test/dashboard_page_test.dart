import 'package:aurachat_mobile/dashboard_page.dart';
import 'package:aurachat_mobile/history_v3.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

const index = ChatIndex(
  projects: {
    'p1': {'id': 'p1', 'name': 'Centro cinofilo'},
  },
  chats: [
    {'id': 'c1', 'title': 'Preventivo', 'project_id': 'p1', 'agent_id': null},
    {'id': 'c2', 'title': '', 'project_id': null, 'agent_id': null},
    {'id': 'a1-direct', 'title': 'Ada', 'project_id': 'p1', 'agent_id': 'a1'},
  ],
  agents: {
    'a1': {
      'id': 'a1',
      'name': 'Ada',
      'role': 'Designer',
      'state': 'active',
      'position': 1,
      'activity': {'kind': 'working', 'conversation_id': 'a1-direct'},
    },
    'a2': {
      'id': 'a2',
      'name': 'Bo',
      'state': 'active',
      'position': 0,
      'activity': {'kind': 'idle'},
    },
  },
);

final tasks = <Map<String, dynamic>>[
  {
    'id': 't1',
    'title': 'Rifinire la dashboard',
    'stage': 'active',
    'project_id': 'p1',
    'agent_id': null,
    'conversation_id': null,
    'children': [
      {
        'id': 't1a',
        'title': 'Grafici',
        'stage': 'active',
        'project_id': 'p1',
        'agent_id': 'a1',
        'conversation_id': 'a1-direct',
      },
    ],
  },
  {
    'id': 't2',
    'title': 'Archiviata',
    'stage': 'done',
    'project_id': 'p1',
    'agent_id': 'a1',
    'conversation_id': 'a1-direct',
    'children': [],
  },
];

final usage = <String, dynamic>{
  'today': '2026-10-03',
  'started_on': '2026-10-02',
  'running_chats': ['c1', 'c2'],
  'rows': [
    {
      'day': '2026-10-02',
      'project_id': 'p1',
      'agent_id': 'a1',
      'requests': 2,
      'tokens': 1200,
      'unpriced_tokens': 0,
      'unpriced_requests': 0,
      'cost_usd': 0.5,
    },
    {
      'day': '2026-10-02',
      'project_id': '',
      'agent_id': '',
      'requests': 1,
      'tokens': 300,
      'unpriced_tokens': 300,
      'unpriced_requests': 1,
      'cost_usd': null,
    },
    {
      'day': '2026-10-03',
      'project_id': 'gone',
      'agent_id': '',
      'requests': 1,
      'tokens': 40,
      'unpriced_tokens': 40,
      'unpriced_requests': 1,
      'cost_usd': null,
    },
  ],
};

void main() {
  test('Italian formats match the desktop dashboard', () {
    expect(formatCount(1234), '1234');
    expect(formatCount(12345), '12.345');
    expect(formatUsd(null), 'Non disponibile');
    expect(formatUsd(0), '0,00\u00a0\$');
    expect(formatUsd(0.0123), '0,012\u00a0\$');
    expect(formatUsd(0.000001), '< 0,00001\u00a0\$');
    expect(formatUsd(12345.5), '12.345,50\u00a0\$');
    expect(formatDay('2026-10-01'), '1 ott');
  });

  test('bins tell unrecorded, unpriced and empty days apart', () {
    final all = dashboardBins(usage, 3);
    expect(
      [for (final b in all) b.day],
      ['2026-10-01', '2026-10-02', '2026-10-03'],
    );
    expect(all[0].observed, isFalse);
    expect(all[0].cost, isNull);
    expect(all[1].tokens, 1500);
    expect(all[1].cost, .5);
    expect(all[1].unpricedRequests, 1);
    expect(all[2].cost, isNull, reason: 'only unpriced requests');

    final project = dashboardBins(usage, 3, project: 'p1');
    expect(project[1].tokens, 1200);
    expect(project[2].cost, 0, reason: 'recorded day without requests');
  });

  test('lists follow the project and agent filters', () {
    expect(dashboardChats(index, usage['running_chats']).map((c) => c['id']), [
      'c1',
      'c2',
    ]);
    expect(
      dashboardChats(
        index,
        usage['running_chats'],
        project: 'p1',
      ).map((c) => c['id']),
      ['c1'],
    );
    expect(dashboardTasks(tasks).map((t) => t['id']), ['t1']);
    expect(dashboardTasks(tasks, agent: 'a1').map((t) => t['id']), ['t1']);
    expect(dashboardTasks(tasks, agent: 'a2'), isEmpty);
    expect(dashboardTaskChat(tasks.first), 'a1-direct');
    expect(dashboardAgents(index, tasks).map((a) => a['id']), ['a1']);
    expect(dashboardAgents(index, tasks, project: 'p1'), hasLength(1));
    expect(dashboardAgents(index, tasks, project: 'other'), isEmpty);

    final filters = dashboardFilters(index, usage['rows']);
    expect(filters.projects, {
      'p1': 'Centro cinofilo',
      'gone': 'Progetto eliminato',
    });
    expect(filters.agents.keys, ['a2', 'a1']);
  });

  testWidgets('dashboard lists live work and opens the tapped chat', (
    tester,
  ) async {
    String? opened;
    DashboardSnapshot? saved;
    var calls = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: DashboardPage(
            pcName: 'PC fixture',
            index: () => index,
            // Streaming on the phone before the PC lists it.
            working: const {'c1'},
            onOpen: (chat) => opened = chat,
            onLoaded: (snapshot) => saved = snapshot,
            request: () async {
              calls++;
              return {
                'usage': {...usage, 'running_chats': <String>[]},
                'tasks': tasks,
              };
            },
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(calls, 1);
    expect(saved?.tasks, tasks);
    expect(find.text('Rifinire la dashboard'), findsOneWidget);
    expect(find.text('Ada · Centro cinofilo'), findsOneWidget);
    expect(find.text('Designer'), findsOneWidget);
    expect(find.text('Bo'), findsNothing);
    expect(find.text('Preventivo'), findsOneWidget);
    expect(find.text('Nuova chat'), findsNothing);

    await tester.tap(find.text('Rifinire la dashboard'));
    await tester.pumpAndSettle();
    expect(opened, 'a1-direct');

    // Filters are chips whose menu opens in place.
    await tester.tap(find.text('7 giorni'));
    await tester.pumpAndSettle();
    expect(find.text('Periodo'), findsOneWidget);
    await tester.tap(find.text('30 giorni'));
    await tester.pumpAndSettle();
    expect(find.text('30 giorni'), findsOneWidget);
    expect(find.text('Periodo'), findsNothing);
  });

  testWidgets('a cached answer shows while the refresh fails', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: DashboardPage(
            pcName: 'PC fixture',
            index: () => index,
            onOpen: (_) {},
            cached: (usage: usage, tasks: tasks, at: DateTime(2026, 1, 1, 9)),
            request: () async => throw StateError('offline'),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Rifinire la dashboard'), findsOneWidget);
    expect(
      find.text(
        'Impossibile aggiornare la dashboard. Tocca Aggiorna per riprovare.',
      ),
      findsOneWidget,
    );
  });

  testWidgets('a failed refresh keeps a retry path', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: DashboardPage(
            pcName: 'PC fixture',
            index: () => index,
            onOpen: (_) {},
            request: () async => throw StateError('offline'),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Impossibile aggiornare la dashboard. Tocca Aggiorna per riprovare.',
      ),
      findsOneWidget,
    );
  });
}

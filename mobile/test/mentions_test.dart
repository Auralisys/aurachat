import 'package:aurachat_mobile/attachment_views.dart';
import 'package:aurachat_mobile/consent_card.dart';
import 'package:aurachat_mobile/mentions.dart';
import 'package:aurachat_mobile/turn_history.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

final _agents = <String, Map<String, dynamic>>{
  'a1': {'name': 'Marta', 'role': 'Ricerca', 'state': 'active'},
  'a2': {'name': 'Mario', 'role': 'Grafica', 'state': 'paused'},
  'a3': {'name': 'Mauro', 'role': 'Vecchio', 'state': 'deleted'},
  'a4': {'name': 'Luca', 'role': 'Codice', 'state': 'active'},
};

Widget _host(Widget child) => MaterialApp(
  theme: auraTheme(),
  home: Scaffold(body: SingleChildScrollView(child: child)),
);

void main() {
  test('the @ query starts a word and follows the cursor', () {
    expect(atQuery('ciao @Ma'), 'Ma');
    expect(atQuery('@'), '');
    expect(atQuery('mail@host'), isNull);
    expect(atQuery('ciao @Ma fine'), isNull);
    expect(atQuery('ciao @Ma fine', 8), 'Ma');
  });

  testWidgets('list: agents first, deleted excluded, paused marked', (
    tester,
  ) async {
    ComposerMention? picked;
    await tester.pumpWidget(
      _host(
        MentionList(
          query: 'ma',
          agents: _agents,
          projectName: 'Sito',
          files: const [
            {
              'path': r'C:\p\main.dart',
              'name': 'main.dart',
              'relative': 'main.dart',
            },
            {
              'path': r'C:\p\readme.md',
              'name': 'readme.md',
              'relative': 'readme.md',
            },
          ],
          onPick: (m) => picked = m,
        ),
      ),
    );
    expect(find.text('Super agents'), findsOneWidget);
    expect(find.text('File di Sito'), findsOneWidget);
    expect(find.byKey(const ValueKey('mention-agent-a1')), findsOneWidget);
    expect(find.byKey(const ValueKey('mention-agent-a2')), findsOneWidget);
    expect(find.byKey(const ValueKey('mention-agent-a3')), findsNothing);
    expect(find.byKey(const ValueKey('mention-agent-a4')), findsNothing);
    expect(
      find.byKey(ValueKey('mention-file-${r'C:\p\main.dart'}')),
      findsOneWidget,
    );
    expect(
      find.byKey(ValueKey('mention-file-${r'C:\p\readme.md'}')),
      findsNothing,
    );
    expect(find.textContaining('In pausa'), findsOneWidget);
    final agentsTop = tester.getTopLeft(find.text('Super agents')).dy;
    final filesTop = tester.getTopLeft(find.text('File di Sito')).dy;
    expect(agentsTop, lessThan(filesTop));

    await tester.tap(find.byKey(const ValueKey('mention-agent-a1')));
    expect(picked, const ComposerMention.agent('a1', 'Marta'));

    await tester.pumpWidget(
      _host(MentionList(query: 'zz', agents: _agents, onPick: (_) {})),
    );
    expect(find.text('Nessun risultato'), findsOneWidget);
    expect(find.text('Nessun agente o file inizia con «@zz».'), findsOneWidget);
  });

  test('payload carries mentions and the file path as a pasted range', () {
    final controller = TextEditingController(text: 'Chiedi a @Ma');
    controller.selection = const TextSelection.collapsed(offset: 12);
    const marta = ComposerMention.agent('a1', 'Marta');
    const file = ComposerMention.file(r'C:\p\main.dart', 'main.dart');
    insertMention(controller, marta);
    expect(controller.text, 'Chiedi a @Marta ');
    controller.text = '${controller.text}di leggere @';
    controller.selection = TextSelection.collapsed(
      offset: controller.text.length,
    );
    insertMention(controller, file);
    controller.text = '${controller.text}grazie @Marta';

    final draft = buildMentionDraft(controller.text, [marta, file]);
    expect(
      draft.content,
      'Chiedi a @Marta di leggere ${r'C:\p\main.dart'} grazie @Marta',
    );
    expect(draft.agentIds, ['a1']);
    expect(draft.paths, [r'C:\p\main.dart']);
    final start = draft.content.indexOf(r'C:\p\main.dart');
    expect(
      mentionPayload(
        draft.content,
        agentIds: draft.agentIds,
        paths: draft.paths,
      ),
      {
        'mentions': [
          {'kind': 'agent', 'agent_id': 'a1'},
        ],
        'pastes': [
          {'start': start, 'end': start + 14, 'kind': 'file'},
        ],
      },
    );
    final many = mentionPayload(
      'x',
      agentIds: ['1', '2', '2', '3', '4', '5', '6', '7'],
    );
    expect((many['mentions'] as List).length, maxAgentMentions);
    expect(mentionPayload('x', agentIds: ['1'], withMentions: false), isEmpty);
  });

  testWidgets('chips show the mention and ✕ removes its text', (tester) async {
    final controller = TextEditingController(text: 'ciao @Mario ');
    const mario = ComposerMention.agent('a2', 'Mario');
    await tester.pumpWidget(
      _host(
        ListenableBuilder(
          listenable: controller,
          builder: (_, _) => MentionChips(
            mentions: activeMentions(controller.text, const [mario]),
            agents: _agents,
            onRemove: (m) => removeMention(controller, m),
          ),
        ),
      ),
    );
    expect(find.byKey(const ValueKey('mention-chip-agent-a2')), findsOneWidget);
    expect(find.textContaining('in pausa'), findsOneWidget);
    await tester.tap(find.byTooltip('Togli Mario'));
    await tester.pump();
    expect(controller.text, 'ciao ');
    expect(find.byKey(const ValueKey('mention-chip-agent-a2')), findsNothing);
  });

  test('stale project_paths replies never replace newer ones', () async {
    final calls = <String>[];
    final search = ProjectPathSearch((q, p) async {
      calls.add(q);
      await Future<void>.delayed(Duration(milliseconds: q == 'a' ? 40 : 1));
      return [
        {'path': '/p/$q', 'name': q},
      ];
    }, delay: const Duration(milliseconds: 5));
    search.update('a', 'p1');
    await Future<void>.delayed(const Duration(milliseconds: 10));
    search.update('ab', 'p1');
    await Future<void>.delayed(const Duration(milliseconds: 80));
    expect(calls, ['a', 'ab']);
    expect(search.files.single['name'], 'ab');
    search.dispose();
  });

  testWidgets('consent card offers four scoped choices', (tester) async {
    final decisions = <(bool, String?)>[];
    Future<void> show(String kind) => tester.pumpWidget(
      _host(
        ConsentCard(
          approval: {
            'id': 'x',
            'action': {'kind': kind, 'path': r'C:\dati'},
          },
          onDecide: (allow, scope) => decisions.add((allow, scope)),
        ),
      ),
    );
    await show('reference_access');
    expect(find.text('Consenti per 10 minuti'), findsOneWidget);
    expect(find.text('Consenti per questa chat'), findsOneWidget);
    expect(find.text('Solo questa volta'), findsOneWidget);
    for (final key in [
      'consent-ten-minutes',
      'consent-chat',
      'consent-once',
      'consent-deny',
    ]) {
      await tester.tap(find.byKey(ValueKey(key)));
    }
    expect(decisions, [
      (true, 'ten_minutes'),
      (true, 'chat_session'),
      (true, 'once'),
      (false, null),
    ]);
    expect(find.textContaining('fino al logout'), findsNothing);

    decisions.clear();
    await show('shell');
    expect(find.text('Consenti per 10 minuti'), findsNothing);
    await tester.tap(find.byKey(const ValueKey('consent-once')));
    expect(decisions, [(true, null)]);
  });

  testWidgets('chat deletion names exact chats with a one-shot decision', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(390, 844));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final decisions = <(bool, String?)>[];
    await tester.pumpWidget(
      _host(
        ConsentCard(
          approval: {
            'id': 'delete',
            'action': {
              'kind': 'delete_project_chats',
              'project': 'Progetto di prova',
              'chats': [
                {'id': 'one', 'title': 'Analisi turni'},
                {'id': 'two', 'title': 'Revisione finale'},
              ],
            },
          },
          onDecide: (allow, scope) => decisions.add((allow, scope)),
        ),
      ),
    );
    expect(find.text('Analisi turni (one)'), findsOneWidget);
    expect(find.text('Revisione finale (two)'), findsOneWidget);
    expect(find.textContaining('Non è un’archiviazione'), findsOneWidget);
    expect(find.text('Consenti per questa chat'), findsNothing);
    await tester.ensureVisible(find.byKey(const ValueKey('consent-once')));
    await tester.tap(find.byKey(const ValueKey('consent-once')));
    expect(decisions, [(true, null)]);
  });

  testWidgets('agent_reply card: answer, open chat and other outcomes', (
    tester,
  ) async {
    String? opened;
    Map<String, dynamic> turn(Map<String, dynamic> card) => {
      'role': 'assistant',
      'content': '',
      'activity': [
        {
          'kind': 'card',
          'id': 'mention:a1',
          'at': 0,
          'card': {
            'type': 'agent_reply',
            'id': 'r1',
            'agent_id': 'a1',
            'name': 'Marta',
            'role': 'Ricerca',
            'avatar_text': 'M',
            'conversation_id': 'a1-direct',
            ...card,
          },
        },
      ],
    };
    await tester.pumpWidget(
      _host(
        TurnHistory(
          message: turn({'status': 'answered', 'text': 'Ecco i dati.'}),
          onOpenAgentChat: (id) => opened = id,
        ),
      ),
    );
    expect(find.text('Marta'), findsOneWidget);
    expect(find.text('Ricerca'), findsOneWidget);
    expect(find.text('Ecco i dati.'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('agent-reply-open')));
    expect(opened, 'a1-direct');

    await tester.pumpWidget(
      _host(
        TurnHistory(
          message: turn({'status': 'paused', 'text': ''}),
          onOpenAgentChat: (_) {},
        ),
      ),
    );
    expect(
      find.text('Marta è in pausa: il messaggio è nella sua chat.'),
      findsOneWidget,
    );

    await tester.pumpWidget(
      _host(
        TurnHistory(
          message: turn({'status': 'deleted', 'text': ''}),
          onOpenAgentChat: (_) {},
        ),
      ),
    );
    expect(find.text('Marta è stato eliminato.'), findsOneWidget);
    expect(find.byKey(const ValueKey('agent-reply-open')), findsNothing);
  });

  testWidgets('the + sheet starts a mention', (tester) async {
    AttachmentPick? pick;
    await tester.pumpWidget(
      _host(
        Builder(
          builder: (context) => TextButton(
            onPressed: () async => pick = await showAttachmentSheet(
              context,
              imageRoom: 4,
              mention: true,
            ),
            child: const Text('+'),
          ),
        ),
      ),
    );
    await tester.tap(find.text('+'));
    await tester.pumpAndSettle();
    expect(find.text('Un Super agent o un file del progetto'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('attach-mention')));
    await tester.pumpAndSettle();
    expect(pick, AttachmentPick.mention);

    final controller = TextEditingController(text: 'ciao');
    startMention(controller);
    expect(controller.text, 'ciao @');
    expect(atQuery(controller.text, controller.selection.baseOffset), '');
  });

  testWidgets('top chips: project only for a new chat, permissions lock', (
    tester,
  ) async {
    var lockedTaps = 0;
    final chosen = <String>[];
    Future<void> show({required bool isNew, required bool locked}) =>
        tester.pumpWidget(
          _host(
            ComposerTopChips(
              isNew: isNew,
              projectLabel: 'Sito',
              deviceOnline: true,
              onProject: () {},
              permissionMode: 'ask',
              permissionLabel: 'Permessi: Richiedi',
              permissions: const [
                ComposerChoice(value: 'ask', label: 'Richiedi'),
                ComposerChoice(value: 'auto', label: 'Per me'),
              ],
              onPermissionSelected: chosen.add,
              locked: locked,
              onLocked: () => lockedTaps++,
              modelName: 'GPT',
              models: const [ComposerChoice(value: 'm', label: 'GPT')],
              selectedModel: 'm',
              onModelSelected: (_) {},
              modelEnabled: !locked,
            ),
          ),
        );
    await show(isNew: true, locked: false);
    expect(find.byKey(const ValueKey('composer-project')), findsOneWidget);
    expect(find.byKey(const ValueKey('composer-permissions')), findsOneWidget);
    expect(find.byKey(const ValueKey('composer-model')), findsOneWidget);
    expect(find.byIcon(Icons.lock_outline_rounded), findsNothing);

    await show(isNew: false, locked: true);
    expect(find.byKey(const ValueKey('composer-project')), findsNothing);
    expect(find.byIcon(Icons.lock_outline_rounded), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('composer-permissions')));
    await tester.pumpAndSettle();
    expect(lockedTaps, 1);
    expect(find.text('Per me'), findsNothing);
    expect(chosen, isEmpty);
  });
}

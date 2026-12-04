import 'package:aurachat_mobile/agent_avatar.dart';
import 'package:aurachat_mobile/app.dart';
import 'package:aurachat_mobile/question_card.dart';
import 'package:aurachat_mobile/turn_history.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:image/image.dart' as img;

Future<void> show(WidgetTester tester, Widget child) => tester.pumpWidget(
  MaterialApp(
    theme: auraTheme(),
    home: Scaffold(body: SingleChildScrollView(child: child)),
  ),
);

const agents = <String, Map<String, dynamic>>{
  'lia': {
    'id': 'lia',
    'name': 'Lia',
    'role': 'Revisioni',
    'avatar_text': 'LI',
    'avatar_color': '#3F7BE0',
    'position': 2,
    'active_chat_ids': ['active'],
  },
  'rod': {
    'id': 'rod',
    'name': 'Rodrigo',
    'avatar_color': '#E0473F',
    'position': 1,
    'state': 'paused',
  },
  'new': {'id': 'new', 'name': 'Nuovo', 'position': 3},
};

void main() {
  group('agent look', () {
    test('monogram and colour follow the desktop agent kit', () {
      expect(agentMonogram(avatarText: ' ab ', name: 'Lia'), 'ab');
      expect(agentMonogram(avatarText: '🦊x', name: 'Lia'), '🦊x');
      expect(agentMonogram(avatarText: '', name: 'élia'), 'É');
      expect(agentMonogram(), '?');
      expect(parseAgentColor('#abc'), '#AABBCC');
      expect(parseAgentColor('3f7be0'), '#3F7BE0');
      expect(parseAgentColor('blue'), isNull);
      expect(agentGradientRgb('nope')[1], 0x8B3FE0);
    });

    testWidgets('an image URL covers the monogram, which stays as fallback', (
      tester,
    ) async {
      expect(
        AgentLook.of({'avatar_url': ' javascript:alert(1) '}).imageUrl,
        isNull,
      );
      expect(AgentLook.of({'avatar_url': 'https://'}).imageUrl, isNull);
      final look = AgentLook.of({
        ...agents['lia']!,
        'avatar_url': ' https://img.test/lia.png ',
      });
      expect(look.imageUrl, 'https://img.test/lia.png');
      // Tests have no network: the image fails and the monogram remains.
      await show(tester, AgentAvatar(look));
      await tester.pumpAndSettle();
      expect(find.byType(Image), findsOneWidget);
      expect(find.text('LI'), findsOneWidget);
      await show(tester, AgentAvatar(AgentLook.of(agents['lia'])));
      expect(find.byType(Image), findsNothing);
    });

    test('the notification icon is a round PNG with the monogram', () {
      final look = AgentLook.of(agents['lia']);
      final png = img.decodePng(agentAvatarPng(look, size: 64))!;
      expect(png.width, 64);
      expect(png.height, 64);
      expect(png.getPixel(0, 0).a, 0, reason: 'corners are transparent');
      expect(png.getPixel(32, 6).a, 255);
      final ink = [
        for (var y = 20; y < 44; y++)
          for (var x = 20; x < 44; x++)
            if (png.getPixel(x, y).r > 240 &&
                png.getPixel(x, y).g > 240 &&
                png.getPixel(x, y).b > 240)
              1,
      ];
      expect(ink, isNotEmpty, reason: 'white monogram in the middle');
      // Non-ASCII monograms leave the disc without text, without failing.
      final emoji = img.decodePng(
        agentAvatarPng(AgentLook.of({'avatar_text': '🦊'}), size: 32),
      )!;
      expect(emoji.getPixel(16, 16).a, 255);
    });
  });

  group('authorship (contracts §4.6)', () {
    test('the byline comes from author, else from the agent chat', () {
      final relayed = AgentByline.of({
        'role': 'assistant',
        'author': {
          'agent_id': 'lia',
          'via': ['rod', 'ghost', 'lia'],
        },
      }, agents: agents)!;
      expect(relayed.name, 'Lia');
      expect(relayed.look.monogram, 'LI');
      expect(relayed.subtitle, 'tramite Rodrigo, un agente');

      final own = AgentByline.of(
        {'role': 'assistant'},
        chat: {'agent_id': 'rod'},
        agents: agents,
      )!;
      expect(own.name, 'Rodrigo');
      expect(own.paused, isTrue);
      expect(own.subtitle, isNull);

      final unknown = AgentByline.of({
        'role': 'assistant',
        'author': {'agent_id': 'gone'},
      })!;
      expect(unknown.name, 'Agente');

      expect(
        AgentByline.of({'role': 'user'}, chat: {'agent_id': 'lia'}),
        isNull,
      );
      expect(AgentByline.of({'role': 'assistant'}, chat: {}), isNull);
    });

    testWidgets('an agent message shows its avatar, name and relay', (
      tester,
    ) async {
      final message = {
        'role': 'assistant',
        'content': 'Ho finito la revisione.',
        'author': {
          'agent_id': 'lia',
          'via': ['rod'],
        },
      };
      await show(
        tester,
        MessageView(
          message: message,
          byline: AgentByline.of(message, agents: agents),
        ),
      );
      expect(
        tester.widget<Text>(find.byKey(const ValueKey('message-author'))).data,
        'Lia',
      );
      expect(find.text('tramite Rodrigo'), findsOneWidget);
      expect(find.text('LI'), findsOneWidget);
      expect(find.bySemanticsLabel('Lia, tramite Rodrigo'), findsOneWidget);

      await show(tester, MessageView(message: {...message, 'author': null}));
      expect(find.byKey(const ValueKey('message-author')), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });

  testWidgets('agents come first; their chats leave projects and recents', (
    tester,
  ) async {
    String? selected;
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: ChatLibrary(
            projects: const {},
            agents: agents,
            chats: const [
              {'id': 'lia-direct', 'title': 'Lia', 'agent_id': 'lia'},
              {'id': 'lia-pr', 'title': 'PR 42', 'agent_id': 'lia'},
              {
                'id': 'active',
                'title': 'In progetto',
                'agent_id': 'lia',
                'origin': 'agent',
                'project_id': 'p',
              },
              {
                'id': 'closed',
                'title': 'Figlia chiusa',
                'agent_id': 'lia',
                'origin': 'agent',
                'project_id': 'p',
              },
              {'id': 'rod-direct', 'title': 'Rodrigo', 'agent_id': 'rod'},
              {'id': 'team', 'title': 'Team', 'type': 'team_management'},
              {'id': 'plain', 'title': 'Chat libera'},
            ],
            onSelect: (chat) => selected = chat['id'],
            onNew: (_) {},
          ),
        ),
      ),
    );
    final order = [
      for (final key in ['agent-rod', 'agent-lia', 'agent-new', 'agent-team'])
        tester.getTopLeft(find.byKey(ValueKey(key))).dy,
    ];
    expect(order, orderedEquals([...order]..sort()));
    expect(
      tester.getTopLeft(find.byKey(const ValueKey('agent-team'))).dy,
      lessThan(tester.getTopLeft(find.text('Chat libera')).dy),
    );
    expect(find.text('Revisioni'), findsOneWidget);
    expect(find.text('Chat non ancora disponibile'), findsOneWidget);
    expect(find.text('PR 42'), findsOneWidget, reason: 'once, under Lia');
    expect(find.text('In progetto'), findsOneWidget);
    expect(find.text('Figlia chiusa'), findsNothing);
    expect(find.text('Team'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('agent-lia')));
    expect(selected, 'lia-direct');
    await tester.tap(find.text('PR 42'));
    expect(selected, 'lia-pr');
    await tester.tap(find.byKey(const ValueKey('agent-team')));
    expect(selected, 'team');
    selected = null;
    await tester.tap(find.byKey(const ValueKey('agent-new')));
    expect(selected, isNull, reason: 'no direct chat published yet');
    expect(tester.takeException(), isNull);
  });

  testWidgets('cards show their title/text fallback in the turn', (
    tester,
  ) async {
    tester.platformDispatcher.localeTestValue = const Locale('it');
    addTearDown(tester.platformDispatcher.clearLocaleTestValue);
    String? opened;
    await show(
      tester,
      TurnHistory(
        onOpenAgentChat: (id) => opened = id,
        message: const {
          'role': 'assistant',
          'content': 'Prima. Dopo.',
          'activity': [
            {
              'kind': 'card',
              'id': 'c1',
              'offset': 7,
              'card': {
                'type': 'dossier',
                'title': 'Dossier PR 42',
                'summary': 'Tre file, nessun rischio.',
              },
            },
            {
              'kind': 'card',
              'id': 'c2',
              'offset': 7,
              'card': {'type': 'report', 'title': 'Rapporto', 'text': 'Fatto.'},
            },
            {
              'kind': 'card',
              'offset': 7,
              'card': {'title': 'Senza id'},
            },
            {
              'kind': 'card',
              'id': 'p3',
              'offset': 7,
              'card': {
                'type': 'agent_project_chat',
                'title': 'Figlia chiusa',
                'conversation_id': 'closed',
              },
            },
          ],
        },
      ),
    );
    expect(find.text('Dossier PR 42'), findsOneWidget);
    expect(find.text('Tre file, nessun rischio.'), findsOneWidget);
    expect(find.text('Fatto.'), findsOneWidget);
    expect(find.text('Senza id'), findsNothing);
    await tester.tap(find.text('Apri chat'));
    expect(opened, 'closed');
    expect(
      tester.getTopLeft(find.byKey(const ValueKey('card-c1'))).dy,
      lessThan(tester.getTopLeft(find.byKey(const ValueKey('card-c2'))).dy),
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('ask_user shows round, title, recommendation and why', (
    tester,
  ) async {
    Map<String, dynamic>? answer;
    await show(
      tester,
      QuestionCard(
        question: const {
          'round': 2,
          'title': 'Rilascio',
          'question': 'Quando pubblichiamo?',
          'choices': ['Oggi', 'Domani'],
          'recommended': 'Domani',
          'why': 'I test notturni non sono ancora finiti.',
        },
        onSubmit: (value) async => answer = value,
      ),
    );
    expect(find.text('Giro 2 · Domanda · Rilascio'), findsOneWidget);
    expect(find.text('Consigliata'), findsOneWidget);
    expect(find.byKey(const ValueKey('question-why')), findsOneWidget);
    expect(
      find.text('I test notturni non sono ancora finiti.'),
      findsOneWidget,
    );
    expect(find.text('Parliamone'), findsOneWidget);
    await tester.tap(find.text('Invia'));
    await tester.pump();
    expect(answer, {
      'action': 'answer',
      'selected': ['Domani'],
      'custom': '',
    });
  });

  testWidgets('a free-text recommendation prefills the answer', (tester) async {
    await show(
      tester,
      QuestionCard(
        question: const {
          'question': 'Nome del ramo?',
          'recommended': 'fix-login',
        },
        onSubmit: (_) async {},
      ),
    );
    expect(find.text('Domanda'), findsOneWidget);
    expect(find.text('fix-login'), findsOneWidget);
    expect(find.text('Consigliata'), findsNothing);
    expect(find.byKey(const ValueKey('question-why')), findsNothing);
  });
}

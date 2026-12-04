import 'package:aurachat_mobile/chat_actions.dart';
import 'package:aurachat_mobile/chat_scroll.dart';
import 'package:aurachat_mobile/library_reveal.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/session_workspace.dart';

void main() => workspaceGlassTests();

void workspaceGlassTests({
  Key? previewKey,
  Future<void> Function(WidgetTester, String)? capture,
}) {
  testWidgets(
    'Workspace glass menu and library underlay preserve chat navigation',
    (tester) async {
      if (capture == null) {
        tester.view.physicalSize = const Size(390, 844);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.resetPhysicalSize);
        addTearDown(tester.view.resetDevicePixelRatio);
      }
      final fixture = SessionWorkspace([
        for (var i = 0; i < 8; i++) ...[
          {
            'role': 'user',
            'content':
                'Rivediamo la schermata ${i + 1}: menu, sidebar e messaggi devono restare chiari anche mentre scorro la conversazione.',
          },
          {
            'role': 'assistant',
            'content':
                '**Interfaccia mobile**\n\nIl menu raccoglie le azioni della conversazione. La libreria resta dietro alla chat, così puoi tornare al punto in cui stavi leggendo.\n\nLe sessioni precedenti rimangono nello storico: le apri solo quando ti servono.',
          },
        ],
      ]);
      fixture.api.projectFixtures = {
        'aura': {'name': 'AuraChat', 'synced_at': 1},
      };
      fixture.api.extraChats = {
        'project-fixture': {
          'id': 'project-fixture',
          'title': 'Interfaccia mobile',
          'project_id': 'aura',
          'message_count': 2,
          'synced_at': 1,
        },
        'recent-fixture': {
          'id': 'recent-fixture',
          'title': 'Appunti e idee',
          'message_count': 2,
          'synced_at': 1,
        },
      };
      await fixture.mount(tester, previewKey: previewKey);
      final reveal = tester.state<LibraryRevealState>(
        find.byType(LibraryReveal),
      );
      final scroll = tester
          .widget<ConversationList>(find.byType(ConversationList))
          .controller;
      final width =
          tester.view.physicalSize.width / tester.view.devicePixelRatio;
      final height =
          tester.view.physicalSize.height / tester.view.devicePixelRatio;
      expect(reveal.isOpen, isFalse);
      expect(scroll.position.maxScrollExtent, greaterThan(500));
      await capture?.call(tester, 'android-ios-glass-chat');

      final anchor = tester.getRect(find.byTooltip('Opzioni chat'));
      await tester.tap(find.byTooltip('Opzioni chat'));
      await tester.pumpAndSettle();
      final rows = find.byType(GlassMenuRow<ChatAction>);
      expect(rows, findsNWidgets(5));
      expect(find.byType(PopupMenuItem<ChatAction>), findsNothing);
      final menu = find.ancestor(
        of: rows.first,
        matching: find.byType(GlassSurface),
      );
      expect(tester.getTopLeft(menu).dy, closeTo(anchor.top, 1));
      expect(tester.getRect(menu).right, lessThanOrEqualTo(width - 16));
      await capture?.call(tester, 'android-ios-glass-menu');
      await tester.tapAt(Offset(8, height * .7));
      await tester.pumpAndSettle();
      expect(rows, findsNothing);

      final offset = scroll.offset;
      await tester.tap(find.byTooltip('Apri menu'));
      await tester.pumpAndSettle();
      expect(reveal.isOpen, isTrue);
      expect(
        tester.getTopLeft(find.byType(Scaffold)).dx,
        greaterThan(width * .75),
      );
      expect(find.text('Super agents'), findsOneWidget);
      expect(find.text('Progetti'), findsOneWidget);
      expect(find.text('Recenti'), findsOneWidget);
      await capture?.call(tester, 'android-ios-glass-sidebar');
      await tester.tap(find.text('Progetti'));
      await tester.pumpAndSettle();
      final project = find.descendant(
        of: find.byType(ChatLibrary),
        matching: find.text('AuraChat'),
      );
      expect(project, findsNothing);
      await tester.pump(const Duration(milliseconds: 250));
      await tester.tap(find.text('Progetti'));
      await tester.pumpAndSettle();
      expect(project, findsOneWidget);
      await tester.tapAt(Offset(width - 12, height / 2));
      await tester.pumpAndSettle();
      expect(reveal.isOpen, isFalse);
      expect(scroll.offset, offset);

      await tester.dragFrom(Offset(12, height * .55), Offset(width * .72, 0));
      await tester.pumpAndSettle();
      expect(reveal.isOpen, isTrue);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(reveal.isOpen, isFalse);
      expect(find.byType(ConversationList), findsOneWidget);
      await tester.dragFrom(
        Offset(width / 2, height * .4),
        const Offset(0, 220),
      );
      await tester.pumpAndSettle();
      expect(reveal.isOpen, isFalse);
      expect(scroll.offset, lessThan(offset));
      expect(tester.takeException(), isNull);
      await fixture.dispose(tester);
    },
  );

  testWidgets('Workspace opens on the Dashboard and swaps sections in place', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final fixture = SessionWorkspace([
      {'role': 'user', 'content': 'Ciao'},
      {'role': 'assistant', 'content': 'Eccomi.'},
    ]);
    await fixture.mount(tester, openChat: false);
    final navigator = tester.state<NavigatorState>(find.byType(Navigator));

    expect(find.text('Dashboard'), findsOneWidget);
    // The fixture PC is on protocol 11: the home explains, it does not push.
    expect(
      find.text('Aggiorna AuraChat sul PC per vedere la Dashboard.'),
      findsOneWidget,
    );
    expect(find.byType(ChatLibrary), findsNothing);

    await tester.tap(find.byTooltip('Apri menu'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Chat e progetti'));
    await tester.pumpAndSettle();
    expect(navigator.canPop(), isFalse);
    expect(find.text('Chat e progetti'), findsOneWidget);
    expect(find.byType(ChatLibrary), findsOneWidget);

    tester
        .widget<ChatLibrary>(find.byType(ChatLibrary))
        .onSelect(fixture.api.chat);
    await tester.pumpAndSettle();
    expect(find.byType(ConversationList), findsOneWidget);

    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Chat e progetti'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Dashboard'), findsOneWidget);
    expect(navigator.canPop(), isFalse);
    expect(tester.takeException(), isNull);
    await fixture.dispose(tester);
  });
}

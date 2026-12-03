import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:aurachat_mobile/ui.dart';

void main() {
  testWidgets(
    'full-screen search filters the index and opens the chosen result once',
    (tester) async {
      String? selected;
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: LibrarySearch(
            results: (query, scope) => ChatLibrary(
              query: query,
              scope: scope,
              projects: const {
                'p': {'name': 'Progetto esempio'},
              },
              chats: const [
                {'id': 'a', 'title': 'Documento esempio', 'project_id': 'p'},
                {'id': 'b', 'title': 'Altro'},
              ],
              onNew: (_) {},
              onSelect: (chat) => selected = chat['id'],
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsNothing);
      expect(
        tester
            .widget<EditableText>(find.byType(EditableText))
            .focusNode
            .hasFocus,
        isTrue,
      );
      await tester.enterText(find.byType(TextField), 'esempio');
      await tester.pumpAndSettle();
      expect(find.text('Documento esempio'), findsOneWidget);
      await tester.tap(find.widgetWithText(ChoiceChip, 'Chat'));
      await tester.pumpAndSettle();
      expect(find.text('Progetto esempio'), findsNothing);
      await tester.tap(find.text('Documento esempio'));
      expect(selected, 'a');
      await tester.tap(find.widgetWithText(ChoiceChip, 'Super agents'));
      await tester.pumpAndSettle();
      expect(find.text('Documento esempio'), findsNothing);
      expect(find.text('Nessun agente trovato.'), findsOneWidget);
    },
  );

  testWidgets('glass respects accessibility settings without losing actions', (
    tester,
  ) async {
    var taps = 0;
    Future<void> render({
      bool highContrast = false,
      bool accessibleNavigation = false,
      bool enabled = true,
    }) => tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: MediaQuery(
          data: MediaQueryData(
            highContrast: highContrast,
            accessibleNavigation: accessibleNavigation,
            disableAnimations: true,
          ),
          child: Scaffold(
            body: RoundButton(
              label: 'Apri menu',
              icon: Icons.menu_rounded,
              onPressed: enabled ? () => taps++ : null,
            ),
          ),
        ),
      ),
    );
    await render();
    expect(find.byType(BackdropFilter), findsOneWidget);
    expect(
      tester.getSemantics(find.byType(IconButton)),
      matchesSemantics(
        label: 'Apri menu',
        isButton: true,
        hasEnabledState: true,
        isEnabled: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
      ),
    );
    final gesture = await tester.startGesture(
      tester.getCenter(find.byType(IconButton)),
    );
    await tester.pump();
    await gesture.cancel();
    await tester.pumpAndSettle();
    expect(taps, 0);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(taps, 1);
    await tester.pump(const Duration(milliseconds: 250));
    await render(highContrast: true);
    expect(find.byType(BackdropFilter), findsNothing);
    await tester.tap(find.byTooltip('Apri menu'));
    expect(taps, 2);
    await render(accessibleNavigation: true);
    expect(find.byType(BackdropFilter), findsNothing);
    await render(enabled: false);
    expect(find.byType(BackdropFilter), findsOneWidget);
    await tester.tap(find.byTooltip('Apri menu'));
    expect(taps, 2);
    expect(tester.takeException(), isNull);
  });

  testWidgets('glass blurs only its clipped backdrop and keeps readable ink', (
    tester,
  ) async {
    const key = ValueKey('glass-pixels');
    for (final emphasized in [false, true]) {
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: Scaffold(
            body: RepaintBoundary(
              key: key,
              child: SizedBox(
                width: 200,
                height: 100,
                child: Stack(
                  children: [
                    const Row(
                      children: [
                        Expanded(
                          child: ColoredBox(
                            color: Colors.black,
                            child: SizedBox(height: 100),
                          ),
                        ),
                        Expanded(
                          child: ColoredBox(
                            color: Colors.white,
                            child: SizedBox(height: 100),
                          ),
                        ),
                      ],
                    ),
                    Positioned(
                      left: 60,
                      top: 20,
                      width: 80,
                      height: 60,
                      child: GlassSurface(
                        emphasized: emphasized,
                        child: const Center(
                          child: SizedBox.square(
                            dimension: 8,
                            child: ColoredBox(color: Colors.white),
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(key),
      );
      final pixels = await tester.runAsync(() async {
        final image = await boundary.toImage();
        try {
          return await image.toByteData(format: ui.ImageByteFormat.rawRgba);
        } finally {
          image.dispose();
        }
      });
      expect(pixels, isNotNull);
      Color pixel(int x, int y) {
        final offset = (y * 200 + x) * 4;
        return Color.fromARGB(
          pixels!.getUint8(offset + 3),
          pixels.getUint8(offset),
          pixels.getUint8(offset + 1),
          pixels.getUint8(offset + 2),
        );
      }

      expect(pixel(60, 20), Colors.black); // Outside the rounded clip.
      expect(pixel(100, 50), Colors.white); // Foreground is not blurred.
      expect(pixel(80, 40), isNot(pixel(120, 40))); // Backdrop still shows.
      expect(
        pixel(80, 40),
        pixel(80, 60),
        reason: 'no painted diagonal highlight',
      );
      // Hairline specular rim: lit at the top edge, dimmer at the bottom.
      expect(pixel(92, 20).r, greaterThan(pixel(92, 40).r));
      expect(pixel(92, 20).r, greaterThan(pixel(92, 79).r));
      final transition = (pixel(98, 40).r - pixel(102, 40).r).abs();
      final distant = (pixel(80, 40).r - pixel(120, 40).r).abs();
      expect(transition, lessThan(distant / 2));
      for (final foreground in [textColor, muted, orchid]) {
        final contrast =
            (foreground.computeLuminance() + .05) /
            (pixel(120, 40).computeLuminance() + .05);
        expect(contrast, greaterThanOrEqualTo(foreground == orchid ? 3 : 4.5));
      }
    }
  });

  testWidgets('glass takes the colour of what passes under it', (tester) async {
    const key = ValueKey('glass-tint');
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: RepaintBoundary(
            key: key,
            child: const SizedBox(
              width: 100,
              height: 100,
              child: ColoredBox(
                color: Color(0xff1a1a9a),
                child: Padding(
                  padding: EdgeInsets.all(20),
                  child: GlassSurface(child: SizedBox.expand()),
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(key),
    );
    final pixels = await tester.runAsync(() async {
      final image = await boundary.toImage();
      try {
        return await image.toByteData(format: ui.ImageByteFormat.rawRgba);
      } finally {
        image.dispose();
      }
    });
    final centre = (50 * 100 + 50) * 4;
    final red = pixels!.getUint8(centre), blue = pixels.getUint8(centre + 2);
    expect(
      blue - red,
      greaterThan(70),
      reason: 'retain backdrop chroma, not just a grey tint',
    );
  });

  testWidgets('scroll edges blur only under floating chrome', (tester) async {
    Future<int> layers({double top = 0, bool highContrast = false}) async {
      await tester.pumpWidget(
        MaterialApp(
          home: MediaQuery(
            data: MediaQueryData(
              padding: EdgeInsets.only(top: top),
              highContrast: highContrast,
            ),
            child: const ScrollEdges(child: SizedBox.expand()),
          ),
        ),
      );
      return find.byType(BackdropFilter).evaluate().length;
    }

    expect(await layers(top: 88), 2);
    expect(await layers(), 0);
    expect(await layers(top: 88, highContrast: true), 0);
  });

  testWidgets('navigation controls stay circular in a wide leading slot', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          appBar: AppBar(
            leadingWidth: 76,
            toolbarHeight: 72,
            leading: Padding(
              padding: const EdgeInsets.only(left: 16, top: 12, bottom: 12),
              child: RoundButton(
                icon: Icons.arrow_back_rounded,
                label: 'Indietro',
                onPressed: () {},
              ),
            ),
            actions: [
              RoundButton(
                icon: Icons.edit_outlined,
                label: 'Nuova',
                onPressed: () {},
              ),
            ],
          ),
        ),
      ),
    );
    final back = tester.getSize(
      find.widgetWithIcon(IconButton, Icons.arrow_back_rounded),
    );
    final next = tester.getSize(
      find.widgetWithIcon(IconButton, Icons.edit_outlined),
    );
    expect(back, const Size(48, 48));
    expect(next, back);
  });
  testWidgets(
    'projects expand, open their chat, and create in the right project',
    (tester) async {
      String? selected, created;
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: Scaffold(
            body: ChatLibrary(
              projects: const {
                'p': {'name': 'AuraChat'},
              },
              chats: const [
                {'id': 'a', 'title': 'Chat del progetto', 'project_id': 'p'},
                {'id': 'b', 'title': 'Chat libera'},
              ],
              onSelect: (chat) => selected = chat['id'],
              onNew: (project) => created = project,
            ),
          ),
        ),
      );
      expect(find.text('Chat del progetto'), findsNothing);
      expect(find.byTooltip('Nuova chat in AuraChat'), findsNothing);
      await tester.tap(find.text('AuraChat'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Chat del progetto'));
      expect(selected, 'a');
      await tester.tap(find.byTooltip('Nuova chat in AuraChat'));
      expect(created, 'p');
      await tester.tap(find.text('AuraChat'));
      await tester.pumpAndSettle();
      expect(find.byTooltip('Nuova chat in AuraChat'), findsNothing);
      expect(find.text('Chat libera'), findsOneWidget);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('working chats show a progress indicator', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: ChatLibrary(
            projects: const {},
            chats: const [
              {'id': 'a', 'title': 'In corso'},
              {'id': 'b', 'title': 'Ferma'},
            ],
            working: const {'a'},
            onSelect: (_) {},
            onNew: (_) {},
          ),
        ),
      ),
    );
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.text('In corso'), findsOneWidget);
    expect(find.text('Ferma'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
    'drawer disclosures survive reopening and keep each chat in the right section',
    (tester) async {
      final folds = LibraryFolds(recentsOpen: false);
      String? selected;
      Widget drawer() => MaterialApp(
        theme: auraTheme(),
        home: Scaffold(
          body: ChatLibrary(
            drawerHeader: const SizedBox.shrink(),
            folds: folds,
            projects: const {
              'p': {'name': 'Progetto di prova'},
            },
            agents: const {
              'a': {'id': 'a', 'name': 'Ada'},
            },
            chats: const [
              {'id': 'a-direct', 'agent_id': 'a', 'title': 'Diretta'},
              {
                'id': 'f',
                'agent_id': 'a',
                'project_id': 'p',
                'title': 'Seguita',
              },
              {'id': 'c', 'title': 'Libera'},
            ],
            onSelect: (chat) => selected = chat['id'],
            onNew: (_) {},
          ),
        ),
      );
      await tester.pumpWidget(drawer());
      expect(find.text('Libera'), findsNothing);
      expect(
        find.text('Seguita'),
        findsNothing,
        reason: 'not an agent-only chat',
      );
      await tester.tap(find.text('Progetto di prova'));
      await tester.pumpAndSettle();
      expect(find.text('Seguita'), findsOneWidget);
      await tester.tap(find.text('Super agents'));
      await tester.tap(find.text('Progetti'));
      await tester.tap(find.text('Recenti'));
      await tester.pumpAndSettle();
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(drawer());
      expect(find.text('Ada'), findsNothing);
      expect(find.text('Diretta'), findsNothing);
      expect(find.text('Progetto di prova'), findsNothing);
      expect(find.text('Libera'), findsOneWidget);
      await tester.tap(find.text('Seguita'));
      expect(selected, 'f');
      await tester.tap(find.text('Recenti'));
      await tester.tap(find.text('Progetti'));
      await tester.pumpAndSettle();
      expect(
        find.text('Seguita'),
        findsOneWidget,
        reason: 'the project stayed expanded',
      );
    },
  );

  testWidgets(
    'search finds project conversations without opening each project',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: Scaffold(
            body: ChatLibrary(
              projects: const {
                'p': {'name': 'Lavoro'},
              },
              chats: const [
                {'id': 'a', 'title': 'La risposta cercata', 'project_id': 'p'},
                {'id': 'b', 'title': 'Un’altra conversazione'},
              ],
              query: 'cercata',
              onSelect: (_) {},
              onNew: (_) {},
            ),
          ),
        ),
      );
      expect(find.text('La risposta cercata'), findsWidgets);
      expect(find.text('Un’altra conversazione'), findsNothing);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    'composer handles multiline drafts, send, stop and large text on narrow phones',
    (tester) async {
      tester.view.physicalSize = const Size(320, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      final controller = TextEditingController();
      final focus = FocusNode();
      addTearDown(controller.dispose);
      addTearDown(focus.dispose);
      var sent = 0, stopped = 0;
      String? selectedModel, selectedPermission;
      Future<void> render(bool busy) => tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: MediaQuery(
            data: const MediaQueryData(
              size: Size(320, 700),
              textScaler: TextScaler.linear(2),
              viewInsets: EdgeInsets.only(bottom: 280),
            ),
            child: Scaffold(
              body: Column(
                children: [
                  const Spacer(),
                  Padding(
                    padding: const EdgeInsets.all(16),
                    child: AuraComposer(
                      controller: controller,
                      focusNode: focus,
                      online: true,
                      busy: busy,
                      onSend: () => sent++,
                      onStop: () => stopped++,
                      onAttach: () {},
                      models: const [
                        ComposerChoice(value: 'a', label: 'Alpha'),
                        ComposerChoice(value: 'b', label: 'Beta'),
                      ],
                      selectedModel: 'a',
                      onModelSelected: (value) => selectedModel = value,
                      permissions: const [
                        ComposerChoice(
                          value: 'ask',
                          label: 'Richiedi approvazione',
                        ),
                        ComposerChoice(value: 'auto', label: 'Approva per me'),
                      ],
                      selectedPermission: 'ask',
                      onPermissionSelected: (value) =>
                          selectedPermission = value,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      );
      await render(false);
      await tester.tap(find.byTooltip('Invia messaggio'));
      expect(sent, 0);
      await tester.enterText(
        find.byKey(const ValueKey('chat-composer')),
        'Prima riga\nSeconda riga',
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Modello: Modello'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Beta'));
      await tester.pumpAndSettle();
      expect(selectedModel, 'b');
      await tester.tap(find.byTooltip('Permessi progetto'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Approva per me'));
      await tester.pumpAndSettle();
      expect(selectedPermission, 'auto');
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Invia messaggio'));
      expect(sent, 1);
      await render(true);
      await tester.tap(find.byTooltip('Interrompi risposta'));
      expect(stopped, 1);
      expect(controller.text, 'Prima riga\nSeconda riga');
      expect(
        tester.getBottomRight(find.byType(AuraComposer)).dy,
        lessThanOrEqualTo(420),
      );
      expect(tester.takeException(), isNull);
    },
  );
  testWidgets(
    'library keeps long names usable with large text and reduced motion',
    (tester) async {
      tester.view.physicalSize = const Size(320, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      String? selected;
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: MediaQuery(
            data: const MediaQueryData(
              size: Size(320, 700),
              textScaler: TextScaler.linear(2),
              disableAnimations: true,
            ),
            child: Scaffold(
              body: ChatLibrary(
                projects: const {
                  'p': {'name': 'Un progetto con un nome molto lungo'},
                },
                chats: const [
                  {
                    'id': 'a',
                    'title': 'Una conversazione con un titolo molto lungo',
                    'project_id': 'p',
                  },
                ],
                onSelect: (chat) => selected = chat['id'] as String,
                onNew: (_) {},
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Un progetto con un nome molto lungo'));
      await tester.pump();
      final row = find.widgetWithText(
        ListTile,
        'Una conversazione con un titolo molto lungo',
      );
      expect(tester.getSize(row).height, greaterThanOrEqualTo(48));
      expect(
        tester
            .getSize(
              find.byTooltip(
                'Nuova chat in Un progetto con un nome molto lungo',
              ),
            )
            .width,
        greaterThanOrEqualTo(48),
      );
      await tester.tap(row);
      expect(selected, 'a');
      expect(tester.takeException(), isNull);
    },
  );
}

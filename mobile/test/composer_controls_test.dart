import 'package:aurachat_mobile/attachment_views.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

Widget host(Widget child) => MaterialApp(
  theme: auraTheme(),
  home: Scaffold(
    body: Align(
      alignment: Alignment.bottomCenter,
      child: Padding(padding: const EdgeInsets.all(16), child: child),
    ),
  ),
);

void main() {
  testWidgets(
    'compact composer expands without losing focus, draft, stop or queue',
    (tester) async {
      tester.view.physicalSize = const Size(320, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final controller = TextEditingController(text: 'La mia bozza');
      final focus = FocusNode();
      addTearDown(controller.dispose);
      addTearDown(focus.dispose);
      Future<void> render(bool compact, {bool dictating = false}) =>
          tester.pumpWidget(
            host(
              AuraComposer(
                controller: controller,
                focusNode: focus,
                compact: compact,
                micActive: dictating,
                onMic: () {},
                online: true,
                busy: true,
                allowQueue: true,
                onAttach: () {},
                onSend: () {},
                onStop: () {},
              ),
            ),
          );
      await render(true);
      final field = find.byKey(const ValueKey('chat-composer'));
      final compactHeight = tester.getSize(find.byType(AuraComposer)).height;
      expect(tester.widget<TextField>(field).maxLines, 1);
      expect(find.byTooltip('Interrompi risposta'), findsOneWidget);
      expect(find.byTooltip('Invia in coda'), findsOneWidget);
      await tester.tap(field);
      await render(false);
      await tester.pumpAndSettle();
      expect(
        tester.getSize(find.byType(AuraComposer)).height,
        greaterThan(compactHeight),
      );
      expect(focus.hasFocus, isTrue);
      await render(false, dictating: true);
      expect(find.byType(DictationWave), findsOneWidget);
      expect(field, findsNothing);
      await render(false);
      expect(focus.hasFocus, isTrue);
      expect(controller.text, 'La mia bozza');
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('composer shares one glass surface with plain secondary tools', (
    tester,
  ) async {
    final controller = TextEditingController(text: 'Un messaggio');
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    var micTaps = 0;
    await tester.pumpWidget(
      host(
        AuraComposer(
          controller: controller,
          focusNode: focus,
          online: true,
          busy: false,
          onSend: () {},
          onStop: () {},
          onAttach: () {},
          models: const [
            ComposerChoice(value: 'a', label: 'Alpha'),
            ComposerChoice(value: 'b', label: 'Beta'),
          ],
          selectedModel: 'a',
          permissions: const [
            ComposerChoice(value: 'ask', label: 'Richiedi approvazione'),
          ],
          selectedPermission: 'ask',
          onMic: () => micTaps++,
        ),
      ),
    );
    expect(find.byIcon(Icons.add_rounded), findsOneWidget);
    expect(find.byIcon(Icons.auto_awesome_rounded), findsOneWidget);
    expect(find.byIcon(Icons.shield_outlined), findsOneWidget);
    expect(find.byIcon(Icons.mic_none_rounded), findsOneWidget);
    final composer = find.byType(AuraComposer);
    final toolbar = find.byKey(const ValueKey('composer-toolbar'));
    expect(
      find.descendant(of: composer, matching: find.byType(GlassSurface)),
      findsOneWidget,
    );
    expect(
      find.descendant(of: toolbar, matching: find.byType(GlassSurface)),
      findsNothing,
    );
    for (final icon in [
      Icons.add_rounded,
      Icons.shield_outlined,
      Icons.auto_awesome_rounded,
      Icons.mic_none_rounded,
    ]) {
      final button = tester.widget<IconButton>(
        find.widgetWithIcon(IconButton, icon),
      );
      for (final states in [
        <WidgetState>{},
        {WidgetState.disabled},
      ]) {
        expect(
          button.style!.backgroundColor!.resolve(states),
          Colors.transparent,
        );
      }
      expect(button.style!.foregroundColor!.resolve({}), textColor);
    }
    // Send is the white 40 px disc with an ink glyph, as in the prototype.
    final send = tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
    );
    expect(send.style!.backgroundColor!.resolve({}), textColor);
    expect(send.style!.foregroundColor!.resolve({}), ink);
    expect(
      send.style!.backgroundColor!.resolve({WidgetState.disabled}),
      raised,
    );
    expect(send.style!.foregroundColor!.resolve({WidgetState.disabled}), faint);
    expect(
      tester.getSize(
        find
            .descendant(
              of: find.byTooltip('Invia messaggio'),
              matching: find.byType(Material),
            )
            .last,
      ),
      const Size(40, 40),
    );
    // Controls are icons: the selected model name stays out of the card.
    expect(find.text('Alpha'), findsNothing);
    await tester.tap(find.byTooltip('Dettatura'));
    expect(micTaps, 1);
    await tester.pump(const Duration(milliseconds: 250));
    final micBounds = tester.getRect(
      find.widgetWithIcon(IconButton, Icons.mic_none_rounded),
    );
    expect(micBounds.size, const Size(48, 48));
    await tester.tapAt(micBounds.centerLeft + const Offset(1, 0));
    expect(micTaps, 2);
    expect(tester.takeException(), isNull);
  });

  testWidgets('model and permission choices open in custom menus', (
    tester,
  ) async {
    final controller = TextEditingController();
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    String? model, permission;
    await tester.pumpWidget(
      host(
        AuraComposer(
          controller: controller,
          focusNode: focus,
          online: true,
          busy: false,
          onSend: () {},
          onStop: () {},
          onAttach: () {},
          models: const [
            ComposerChoice(value: 'a', label: 'Alpha'),
            ComposerChoice(
              value: 'b',
              label: 'Beta',
              description: 'Modello di riserva',
            ),
          ],
          selectedModel: 'a',
          onModelSelected: (value) => model = value,
          permissions: const [
            ComposerChoice(value: 'ask', label: 'Richiedi approvazione'),
            ComposerChoice(value: 'full', label: 'Accesso completo'),
          ],
          selectedPermission: 'ask',
          onPermissionSelected: (value) => permission = value,
        ),
      ),
    );
    await tester.tap(find.byTooltip('Modello: Modello'));
    await tester.pumpAndSettle();
    expect(find.byType(GlassMenuRow<String>), findsNWidgets(2));
    expect(find.byType(BottomSheet), findsNothing);
    expect(find.text('Modello di riserva'), findsOneWidget);
    await tester.tap(find.text('Beta'));
    await tester.pumpAndSettle();
    expect(model, 'b');
    expect(find.byType(GlassMenuRow<String>), findsNothing);

    await tester.tap(find.byTooltip('Permessi progetto'));
    await tester.pumpAndSettle();
    expect(find.byType(BottomSheet), findsNothing);
    await tester.tap(find.text('Accesso completo'));
    await tester.pumpAndSettle();
    expect(permission, 'full');
    expect(tester.takeException(), isNull);
  });

  testWidgets('disabled model menu cannot be opened while offline', (
    tester,
  ) async {
    final controller = TextEditingController();
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    await tester.pumpWidget(
      host(
        AuraComposer(
          controller: controller,
          focusNode: focus,
          online: false,
          busy: false,
          onSend: () {},
          onStop: () {},
          onAttach: () {},
          models: const [ComposerChoice(value: 'a', label: 'Alpha')],
        ),
      ),
    );
    await tester.tap(find.byTooltip('Modello: Modello'));
    await tester.pumpAndSettle();
    expect(find.byType(GlassMenuRow<String>), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('composer menus stay inside 20 px side margins', (tester) async {
    tester.view.physicalSize = const Size(320, 700);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final controller = TextEditingController();
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        home: MediaQuery(
          data: const MediaQueryData(size: Size(320, 700)),
          child: Scaffold(
            body: Align(
              alignment: Alignment.bottomCenter,
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: AuraComposer(
                  controller: controller,
                  focusNode: focus,
                  online: true,
                  busy: false,
                  onSend: () {},
                  onStop: () {},
                  onAttach: () {},
                  permissions: const [
                    ComposerChoice(
                      value: 'ask',
                      label: 'Richiedi approvazione',
                      description: 'Chiede conferma prima di agire.',
                    ),
                    ComposerChoice(value: 'auto', label: 'Approva per me'),
                  ],
                  selectedPermission: 'ask',
                  onPermissionSelected: (_) {},
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.byTooltip('Permessi progetto'));
    await tester.pumpAndSettle();
    final menu = tester.getRect(find.byType(GlassMenuRow<String>).first);

    expect(menu.left, greaterThanOrEqualTo(20));
    expect(menu.right, lessThanOrEqualTo(300));
    expect(tester.takeException(), isNull);
  });

  testWidgets('dictation row: X discards, check fills the draft, never sends', (
    tester,
  ) async {
    final controller = TextEditingController(text: 'Bozza');
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    var sent = 0, mic = 0, cancel = 0;
    Future<void> render({required bool active, required bool busy}) =>
        tester.pumpWidget(
          host(
            AuraComposer(
              controller: controller,
              focusNode: focus,
              online: true,
              busy: false,
              onSend: () => sent++,
              onStop: () {},
              onAttach: () {},
              micActive: active,
              micBusy: busy,
              onMic: () => mic++,
              onMicCancel: () => cancel++,
            ),
          ),
        );
    await render(active: true, busy: false);
    // The row replaces text and toolbar: no send, no other tools.
    expect(find.byKey(const ValueKey('composer-dictation')), findsOneWidget);
    expect(find.bySemanticsLabel('Sto ascoltando'), findsOneWidget);
    expect(find.byType(TextField), findsNothing);
    expect(find.byTooltip('Invia messaggio'), findsNothing);
    expect(find.byTooltip('Allega'), findsNothing);
    final discard = tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.close_rounded),
    );
    expect(discard.style!.backgroundColor!.resolve({}), Colors.transparent);
    expect(discard.style!.foregroundColor!.resolve({}), textColor);
    final confirm = tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.check_rounded),
    );
    expect(confirm.style!.backgroundColor!.resolve({}), textColor);
    expect(confirm.style!.foregroundColor!.resolve({}), ink);
    expect(
      tester
          .getSize(
            find
                .descendant(
                  of: find.byTooltip('Usa il testo detto'),
                  matching: find.byType(Material),
                )
                .last,
          )
          .width,
      40,
    );
    expect(
      tester.getSize(find.widgetWithIcon(IconButton, Icons.check_rounded)),
      const Size(48, 48),
    );

    await tester.tap(find.byTooltip('Annulla la dettatura'));
    expect((cancel, mic, sent), (1, 0, 0));
    await tester.tap(find.byTooltip('Usa il testo detto'));
    expect((cancel, mic, sent), (1, 1, 0));
    expect(controller.text, 'Bozza');

    await render(active: false, busy: false);
    expect(find.byType(TextField), findsOneWidget);
    await tester.tap(find.byTooltip('Dettatura'));
    expect(mic, 2);
    await render(active: false, busy: true);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    final send = tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
    );
    expect(send.onPressed, isNull);
    expect(sent, 0);
    expect(tester.takeException(), isNull);
  });

  testWidgets('send and stop follow the desktop composer logic', (
    tester,
  ) async {
    final controller = TextEditingController();
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    var sent = 0, stopped = 0;
    Future<void> render(bool busy) => tester.pumpWidget(
      host(
        AuraComposer(
          controller: controller,
          focusNode: focus,
          online: true,
          busy: busy,
          allowQueue: true,
          onSend: () => sent++,
          onStop: () => stopped++,
          onAttach: () {},
        ),
      ),
    );
    await render(true);
    expect(find.byTooltip('Interrompi risposta'), findsOneWidget);
    final stop = tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.stop_rounded),
    );
    expect(stop.style!.backgroundColor!.resolve({}), textColor);
    expect(stop.style!.foregroundColor!.resolve({}), ink);
    expect(
      tester.getSize(find.widgetWithIcon(IconButton, Icons.stop_rounded)),
      const Size(48, 48),
    );
    expect(find.byTooltip('Invia in coda'), findsNothing);
    await tester.enterText(
      find.byKey(const ValueKey('chat-composer')),
      'Bozza',
    );
    await tester.pump();
    expect(find.byTooltip('Interrompi risposta'), findsOneWidget);
    expect(find.byTooltip('Invia in coda'), findsOneWidget);
    await render(false);
    expect(find.byTooltip('Interrompi risposta'), findsNothing);
    expect(find.byTooltip('Invia messaggio'), findsOneWidget);
    // Plain tools and the filled send share generous invisible touch targets.
    expect(
      tester.getSize(
        find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
      ),
      const Size(48, 48),
    );
    expect(
      tester.getSize(find.widgetWithIcon(IconButton, Icons.mic_none_rounded)),
      tester.getSize(
        find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
      ),
    );
    expect(
      tester.getSize(
        find.widgetWithIcon(IconButton, Icons.auto_awesome_rounded),
      ),
      tester.getSize(
        find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
      ),
    );
    expect(sent, 0);
    expect(stopped, 0);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
    'plain toolbar wraps with stop and queued send on narrow phones',
    (tester) async {
      tester.view.physicalSize = const Size(320, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      final controller = TextEditingController(text: 'Un messaggio in coda');
      final focus = FocusNode();
      addTearDown(controller.dispose);
      addTearDown(focus.dispose);
      var stopped = 0, queued = 0;
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: MediaQuery(
            data: const MediaQueryData(
              size: Size(320, 700),
              textScaler: TextScaler.linear(2),
              viewInsets: EdgeInsets.only(bottom: 280),
              disableAnimations: true,
            ),
            child: Scaffold(
              body: Align(
                alignment: Alignment.bottomCenter,
                child: Padding(
                  padding: const EdgeInsets.all(16),
                  child: AuraComposer(
                    controller: controller,
                    focusNode: focus,
                    online: true,
                    busy: true,
                    allowQueue: true,
                    onSend: () => queued++,
                    onStop: () => stopped++,
                    onAttach: () {},
                    onMic: () {},
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      final toolbar = find.byKey(const ValueKey('composer-toolbar'));
      expect(tester.getSize(toolbar).height, greaterThan(48));
      for (final button
          in find
              .descendant(of: toolbar, matching: find.byType(IconButton))
              .evaluate()) {
        final rect = tester.getRect(find.byWidget(button.widget));
        expect(rect.size, const Size(48, 48));
        expect(rect.left, greaterThanOrEqualTo(16));
        expect(rect.right, lessThanOrEqualTo(304));
        expect(rect.bottom, lessThanOrEqualTo(420));
      }
      await tester.tap(find.byTooltip('Interrompi risposta'));
      await tester.tap(find.byTooltip('Invia in coda'));
      expect(stopped, 1);
      expect(queued, 1);
      expect(controller.text, 'Un messaggio in coda');
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('attachments alone can be sent once images are ready', (
    tester,
  ) async {
    final controller = TextEditingController();
    final focus = FocusNode();
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    var sent = 0, attach = 0;
    Future<void> render({bool files = false, bool preparing = false}) =>
        tester.pumpWidget(
          host(
            AuraComposer(
              controller: controller,
              focusNode: focus,
              online: true,
              busy: false,
              onSend: () => sent++,
              onStop: () {},
              onAttach: () => attach++,
              attachments: const Text('Allegati'),
              hasAttachments: files,
              preparing: preparing,
            ),
          ),
        );
    IconButton send() => tester.widget<IconButton>(
      find.widgetWithIcon(IconButton, Icons.arrow_upward_rounded),
    );
    await render();
    expect(find.text('Allegati'), findsOneWidget);
    expect(send().onPressed, isNull);
    await tester.tap(find.byTooltip('Allega'));
    expect(attach, 1);
    await render(files: true, preparing: true);
    expect(find.byTooltip('Preparazione immagini…'), findsOneWidget);
    expect(send().onPressed, isNull);
    await render(files: true);
    await tester.tap(find.byTooltip('Invia messaggio'));
    expect(sent, 1);
    expect(tester.takeException(), isNull);
  });

  testWidgets('attach sheet keeps files available at the image limit', (
    tester,
  ) async {
    AttachmentPick? picked;
    Future<void> open(int room) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: Scaffold(
            body: Builder(
              builder: (context) => TextButton(
                onPressed: () async => picked = await showAttachmentSheet(
                  context,
                  imageRoom: room,
                ),
                child: const Text('Apri'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Apri'));
      await tester.pumpAndSettle();
    }

    await open(0);
    await tester.tap(find.byKey(const ValueKey('attach-photos')));
    await tester.pumpAndSettle();
    expect(find.text('Allega'), findsOneWidget);
    expect(picked, isNull);
    await tester.tap(find.byKey(const ValueKey('attach-files')));
    await tester.pumpAndSettle();
    expect(picked, AttachmentPick.files);
    await open(3);
    await tester.tap(find.byKey(const ValueKey('attach-camera')));
    await tester.pumpAndSettle();
    expect(picked, AttachmentPick.camera);
    expect(tester.takeException(), isNull);
  });

  testWidgets('nav context label shows project and PC status', (tester) async {
    var deviceTaps = 0;
    Future<void> render({required bool online}) => tester.pumpWidget(
      MaterialApp(
        theme: auraTheme(),
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(
            context,
          ).copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: Scaffold(
          appBar: AppBar(
            title: ChatContextLabel(
              project: 'AuraChat',
              pc: 'PC di Lorenzo',
              online: online,
              onTap: () => deviceTaps++,
            ),
          ),
        ),
      ),
    );
    Color dot() =>
        (tester
                    .widget<Container>(
                      find.byWidgetPredicate(
                        (widget) =>
                            widget is Container &&
                            widget.constraints?.maxWidth == 6,
                      ),
                    )
                    .decoration!
                as BoxDecoration)
            .color!;
    await render(online: true);
    expect(find.text('AuraChat'), findsOneWidget);
    expect(find.text('PC di Lorenzo'), findsOneWidget);
    expect(find.text(' • '), findsOneWidget);
    expect(find.byIcon(Icons.keyboard_arrow_down_rounded), findsOneWidget);
    expect(dot(), const Color(0xff38c49b));
    await tester.tap(find.byTooltip('Cambia PC'));
    expect(deviceTaps, 1);
    await render(online: false);
    expect(dot(), muted);
    expect(tester.takeException(), isNull);
  });
}

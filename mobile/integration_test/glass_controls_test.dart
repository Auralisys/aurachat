import 'dart:convert';
import 'dart:ui' as ui;

import 'package:aurachat_mobile/attachment_views.dart';
import 'package:aurachat_mobile/aura_icons.dart';
import 'package:aurachat_mobile/chat_actions.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const previewKey = ValueKey('preview');
  final previews = <Map<String, String>>[];

  Future<void> capture(WidgetTester tester, String name) async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(
      find.byKey(previewKey),
    );
    final image = await boundary.toImage(pixelRatio: 2);
    try {
      final data = await image.toByteData(format: ui.ImageByteFormat.png);
      if (data == null) throw StateError('Preview capture returned no image');
      previews.add({
        'name': name,
        'png': base64Encode(data.buffer.asUint8List()),
      });
      binding.reportData = {'previews': previews};
    } finally {
      image.dispose();
    }
  }

  testWidgets('native mobile controls keep their actions without a gateway', (
    tester,
  ) async {
    final controller = TextEditingController(
      text: 'Prepara un riepilogo delle modifiche.',
    );
    final focus = FocusNode();
    final accessible = ValueNotifier(false);
    final dictating = ValueNotifier(false);
    addTearDown(controller.dispose);
    addTearDown(focus.dispose);
    addTearDown(accessible.dispose);
    addTearDown(dictating.dispose);
    final scaffold = GlobalKey<ScaffoldState>();
    var sent = 0, cancelled = 0;
    String? selectedModel, selectedPermission;
    AttachmentPick? attachment;

    await tester.pumpWidget(
      RepaintBoundary(
        key: previewKey,
        child: MaterialApp(
          debugShowCheckedModeBanner: false,
          theme: auraTheme(),
          builder: (context, child) => ValueListenableBuilder(
            valueListenable: accessible,
            builder: (context, value, _) => MediaQuery(
              data: MediaQuery.of(context).copyWith(
                highContrast: value,
                disableAnimations: value,
                textScaler: TextScaler.linear(value ? 2 : 1),
              ),
              child: child!,
            ),
          ),
          home: Builder(
            builder: (context) => Scaffold(
              key: scaffold,
              appBar: AppBar(
                toolbarHeight: 64,
                leadingWidth: 72,
                leading: Padding(
                  padding: const EdgeInsets.only(left: 12, top: 8, bottom: 8),
                  child: RoundButton(
                    icon: Icons.menu_rounded,
                    label: 'Apri menu',
                    onPressed: () => scaffold.currentState!.openDrawer(),
                  ),
                ),
                title: MediaQuery.withClampedTextScaling(
                  maxScaleFactor: 1.4,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Text('AuraChat'),
                      ChatContextLabel(
                        project: 'AuraChat',
                        pc: 'PC di prova',
                        online: true,
                        onTap: () {},
                      ),
                    ],
                  ),
                ),
                actions: [
                  Padding(
                    padding: const EdgeInsets.only(right: 12),
                    child: ChatActionsMenu(onSelected: (_) {}),
                  ),
                ],
              ),
              drawer: Drawer(
                backgroundColor: sidebar,
                child: SafeArea(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      const Padding(
                        padding: EdgeInsets.all(24),
                        child: Text('AuraChat', style: TextStyle(fontSize: 22)),
                      ),
                      Expanded(
                        child: ChatLibrary(
                          projects: const {
                            'aura': {'name': 'AuraChat'},
                          },
                          chats: const [
                            {'id': 'one', 'title': 'Interfaccia mobile'},
                          ],
                          onSelect: (_) {},
                          onNew: (_) {},
                        ),
                      ),
                      ListTile(
                        leading: const SizedBox.square(
                          dimension: 40,
                          child: GlassSurface(
                            child: Icon(
                              Icons.description_outlined,
                              color: textColor,
                            ),
                          ),
                        ),
                        title: const Text('Skill'),
                        subtitle: const Text('Globali e di progetto sul PC'),
                        onTap: () => scaffold.currentState!.closeDrawer(),
                      ),
                      Padding(
                        padding: const EdgeInsets.all(20),
                        child: Row(
                          children: [
                            Expanded(
                              child: Align(
                                alignment: Alignment.centerLeft,
                                heightFactor: 1,
                                child: GlassSurface(
                                  emphasized: true,
                                  child: TextButton.icon(
                                    style: glassButtonStyle(),
                                    onPressed: () =>
                                        scaffold.currentState!.closeDrawer(),
                                    icon: const AuraGlyph('new_chat', size: 20),
                                    label: const Text('Nuova chat'),
                                  ),
                                ),
                              ),
                            ),
                            const SizedBox(width: 12),
                            RoundButton(
                              icon: Icons.logout_rounded,
                              label: 'Esci dall’account',
                              onPressed: () {},
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              body: SafeArea(
                child: Column(
                  children: [
                    Expanded(
                      child: ChatLibrary(
                        projects: const {
                          'aura': {'name': 'AuraChat'},
                        },
                        chats: const [
                          {'id': 'one', 'title': 'Interfaccia mobile'},
                          {'id': 'two', 'title': 'Skill del progetto'},
                        ],
                        onSelect: (_) {},
                        onNew: (_) {},
                      ),
                    ),
                    Padding(
                      padding: const EdgeInsets.all(12),
                      child: ValueListenableBuilder(
                        valueListenable: dictating,
                        builder: (context, recording, _) => AuraComposer(
                          controller: controller,
                          focusNode: focus,
                          online: true,
                          busy: false,
                          onSend: () => sent++,
                          onStop: () {},
                          onAttach: () async {
                            attachment = await showAttachmentSheet(
                              context,
                              imageRoom: 3,
                            );
                          },
                          micActive: recording,
                          // ✓ adds the transcript to the draft; X drops it.
                          onMic: () {
                            if (recording) {
                              controller.text += ' Testo detto.';
                            }
                            dictating.value = !recording;
                          },
                          onMicCancel: () {
                            cancelled++;
                            dictating.value = false;
                          },
                          models: const [
                            ComposerChoice(
                              value: 'a',
                              label: 'Modello di prova',
                            ),
                            ComposerChoice(value: 'b', label: 'Altro modello'),
                          ],
                          onModelSelected: (value) => selectedModel = value,
                          permissions: const [
                            ComposerChoice(
                              value: 'ask',
                              label: 'Richiedi approvazione',
                            ),
                            ComposerChoice(
                              value: 'auto',
                              label: 'Approva per me',
                            ),
                          ],
                          onPermissionSelected: (value) =>
                              selectedPermission = value,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Apri menu'));
    await tester.pumpAndSettle();
    expect(scaffold.currentState!.isDrawerOpen, isTrue);
    scaffold.currentState!.closeDrawer();
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Modello: Modello'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Altro modello'));
    await tester.pumpAndSettle();
    expect(selectedModel, 'b');
    await tester.tap(find.byTooltip('Permessi progetto'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Approva per me'));
    await tester.pumpAndSettle();
    expect(selectedPermission, 'auto');
    await tester.tap(find.byTooltip('Invia messaggio'));
    expect(sent, 1);
    await capture(tester, 'android-glass-controls');
    final draft = controller.text;
    await tester.tap(find.byTooltip('Dettatura'));
    // The wave never settles while recording: pump a fixed time instead.
    await tester.pump(const Duration(milliseconds: 450));
    expect(find.byKey(const ValueKey('composer-dictation')), findsOneWidget);
    await capture(tester, 'android-glass-dictation');
    await tester.tap(find.byTooltip('Annulla la dettatura'));
    await tester.pumpAndSettle();
    expect((cancelled, sent, controller.text), (1, 1, draft));
    await tester.tap(find.byTooltip('Dettatura'));
    await tester.pump(const Duration(milliseconds: 200));
    await tester.tap(find.byTooltip('Usa il testo detto'));
    await tester.pumpAndSettle();
    expect((cancelled, sent), (1, 1));
    expect(controller.text, '$draft Testo detto.');
    expect(find.byKey(const ValueKey('composer-dictation')), findsNothing);
    await tester.tap(find.byTooltip('Allega'));
    await tester.pumpAndSettle();
    await capture(tester, 'android-glass-attachments');
    await tester.tap(find.byKey(const ValueKey('attach-files')));
    await tester.pumpAndSettle();
    expect(attachment, AttachmentPick.files);
    await tester.tap(find.byTooltip('Apri menu'));
    await tester.pumpAndSettle();
    await capture(tester, 'android-glass-sidebar');
    await tester.tap(find.text('Skill'));
    await tester.pumpAndSettle();
    expect(scaffold.currentState!.isDrawerOpen, isFalse);
    accessible.value = true;
    await tester.pumpAndSettle();
    expect(find.byType(BackdropFilter), findsNothing);
    await capture(tester, 'android-glass-accessibility');
    await tester.tap(find.byTooltip('Apri menu'));
    await tester.pumpAndSettle();
    await capture(tester, 'android-glass-sidebar-large-text');
    await tester.tap(find.text('Nuova chat').last);
    await tester.pumpAndSettle();
    expect(scaffold.currentState!.isDrawerOpen, isFalse);
    expect(tester.takeException(), isNull);
  });
}

import 'dart:ui' show SemanticsAction;

import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('RD holds the supplied fade, releases it and emits one haptic', (
    tester,
  ) async {
    var taps = 0;
    final haptics = <Object?>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'HapticFeedback.vibrate') {
          haptics.add(call.arguments);
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Center(
            child: RDGestureDetector(
              onTap: () => taps++,
              child: const SizedBox(width: 80, height: 48),
            ),
          ),
        ),
      ),
    );
    final opacity = find.byType(AnimatedOpacity);
    final finger = await tester.startGesture(
      tester.getCenter(find.byType(RDGestureDetector)),
    );
    await tester.pump(const Duration(milliseconds: 120));
    expect(tester.widget<AnimatedOpacity>(opacity).opacity, .6);
    await tester.pump(const Duration(seconds: 2));
    expect(tester.widget<AnimatedOpacity>(opacity).opacity, .6);
    expect(taps, 0);
    await finger.up();
    await tester.pumpAndSettle();
    expect(tester.widget<AnimatedOpacity>(opacity).opacity, 1);
    expect(taps, 1);
    expect(haptics, ['HapticFeedbackType.selectionClick']);
  });

  testWidgets('a scroll cancels the press without swallowing list movement', (
    tester,
  ) async {
    var taps = 0;
    final scroll = ScrollController();
    addTearDown(scroll.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ListView(
            controller: scroll,
            children: [
              RDGestureDetector(
                onTap: () => taps++,
                child: const SizedBox(height: 180),
              ),
              const SizedBox(height: 1600),
            ],
          ),
        ),
      ),
    );
    final finger = await tester.startGesture(const Offset(150, 140));
    await tester.pump(const Duration(milliseconds: 120));
    await finger.moveBy(const Offset(0, -60));
    await tester.pump();
    await finger.moveBy(const Offset(0, -60));
    await finger.up();
    await tester.pumpAndSettle();
    expect(taps, 0);
    expect(scroll.offset, greaterThan(0));
    expect(
      tester.widget<AnimatedOpacity>(find.byType(AnimatedOpacity)).opacity,
      1,
    );
  });

  testWidgets(
    'keyboard and semantics use RD; disabled controls cannot activate',
    (tester) async {
      var taps = 0;
      Future<void> render(bool enabled) => tester.pumpWidget(
        MaterialApp(
          theme: auraTheme(),
          home: Scaffold(
            body: RDButton.icon(
              tooltip: 'Azione',
              icon: const Icon(Icons.add),
              onPressed: enabled ? () => taps++ : null,
            ),
          ),
        ),
      );
      await render(true);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump(const Duration(milliseconds: 250));
      expect(taps, 1);
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump(const Duration(milliseconds: 250));
      expect(taps, 2);
      final semantics = tester.ensureSemantics();
      await tester.pump();
      final node = tester.getSemantics(find.byType(RDGestureDetector));
      node.owner!.performAction(node.id, SemanticsAction.tap);
      await tester.pump(const Duration(milliseconds: 250));
      expect(taps, 3);
      await render(false);
      await tester.tap(find.byType(RDGestureDetector));
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      expect(taps, 3);
      semantics.dispose();
    },
  );
}

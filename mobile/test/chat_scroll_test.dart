import 'package:aurachat_mobile/chat_scroll.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, dynamic> msg(String role) => {'role': role, 'content': role};

Widget item(double height, [Key? key]) => SizedBox(key: key, height: height);

// Header and composer floating over the list, as when the keyboard is down.
const floating = EdgeInsets.only(top: 100, bottom: 80);

Widget host(
  ScrollController controller,
  List<Widget> children, {
  int? anchor,
  double height = 600,
  EdgeInsets insets = EdgeInsets.zero,
}) => MaterialApp(
  home: Scaffold(
    body: Builder(
      builder: (context) => MediaQuery(
        data: MediaQuery.of(context).copyWith(padding: insets),
        child: Align(
          alignment: Alignment.topCenter,
          child: SizedBox(
            height: height,
            child: ConversationList(
              controller: controller,
              anchorIndex: anchor,
              children: children,
            ),
          ),
        ),
      ),
    ),
  ),
);

Future<ChatScrollController> open(
  WidgetTester tester,
  List<Widget> children, {
  int? anchor,
  EdgeInsets insets = EdgeInsets.zero,
}) async {
  final controller = ChatScrollController();
  addTearDown(controller.dispose);
  await tester.pumpWidget(
    host(controller, children, anchor: anchor, insets: insets),
  );
  await tester.pumpAndSettle();
  return controller;
}

/// The keyboard slides in over a few frames: the bars stop floating and the
/// list shrinks; then it slides out the same way.
Future<void> keyboard(
  WidgetTester tester,
  ChatScrollController controller,
  List<Widget> children, {
  required void Function() check,
}) async {
  for (final height in [560.0, 450.0, 300.0, 450.0, 560.0]) {
    await tester.pumpWidget(host(controller, children, height: height));
    check();
  }
  await tester.pumpWidget(host(controller, children, insets: floating));
  await tester.pumpAndSettle();
  check();
}

final latest = find.byTooltip('Vai in fondo');

// Ten earlier messages (1000), the prompt at index 10, then the answer.
List<Widget> chat({double prompt = 100, required double answer}) => [
  for (var i = 0; i < 10; i++) item(100),
  item(prompt),
  item(answer),
];

void main() {
  test('lastPromptIndex is the last user message', () {
    expect(lastPromptIndex([]), isNull);
    expect(lastPromptIndex([msg('assistant')]), isNull);
    expect(
      lastPromptIndex([
        msg('user'),
        msg('assistant'),
        msg('user'),
        msg('assistant'),
      ]),
      2,
    );
  });

  test(
    'landingOffset starts on the prompt, or on the answer if the prompt is tall',
    () {
      double at(double prompt, {double max = 3000}) => landingOffset(
        top: 1000,
        promptHeight: prompt,
        viewport: 600,
        max: max,
      );
      expect(at(100), 988);
      expect(at(240), 988);
      expect(at(241), 1229);
      expect(at(100, max: 500), 500);
      expect(
        landingOffset(top: 4, promptHeight: 50, viewport: 600, max: 900),
        0,
      );
    },
  );

  testWidgets('a long answer opens on the start of its prompt', (tester) async {
    final controller = await open(tester, chat(answer: 2000), anchor: 10);
    // Prompt top = 20 padding + 1000, minus the gap.
    expect(controller.offset, 1008);
    expect(tester.widget<Opacity>(find.byType(Opacity)).opacity, 1);
  });

  testWidgets('a tall prompt opens on the start of the answer', (tester) async {
    final controller = await open(
      tester,
      chat(prompt: 400, answer: 2000),
      anchor: 10,
    );
    expect(controller.offset, 20 + 1000 + 400 - 12);
  });

  testWidgets('an exchange that fits on screen opens at the bottom', (
    tester,
  ) async {
    final controller = await open(tester, chat(answer: 300), anchor: 10);
    expect(controller.offset, controller.position.maxScrollExtent);
    expect(controller.offset, greaterThan(0));
  });

  testWidgets('without an anchor the chat opens at the bottom', (tester) async {
    final controller = await open(tester, chat(answer: 2000));
    expect(controller.offset, controller.position.maxScrollExtent);
  });

  testWidgets('a live update must not cancel an ongoing drag near the bottom', (
    tester,
  ) async {
    final controller = await open(tester, chat(answer: 2000));
    final bottom = controller.offset;
    final finger = await tester.startGesture(
      tester.getCenter(find.byType(ListView)),
    );
    await finger.moveBy(const Offset(0, 40));
    await tester.pump();
    await finger.moveBy(const Offset(0, 32));
    final before = controller.offset;
    expect(bottom - before, inExclusiveRange(0, 120));
    controller.followAfterLayout(within: 120);
    await tester.pumpWidget(host(controller, chat(answer: 2200)));
    await finger.moveBy(const Offset(0, 60));
    await tester.pump();
    expect(
      controller.offset,
      lessThan(before - 40),
      reason:
          'the same finger must still move the conversation after a snapshot',
    );
    await finger.up();
  });

  testWidgets(
    'follow growing content only while the same viewport remains idle',
    (tester) async {
      final controller = await open(tester, chat(answer: 2000));
      controller.followAfterLayout(within: 100);
      await tester.pumpWidget(host(controller, chat(answer: 2300)));
      final end = controller.offset;
      expect(end, controller.position.maxScrollExtent);
      controller.followAfterLayout(within: 100);
      final finger = await tester.startGesture(
        tester.getCenter(find.byType(ListView)),
      );
      await tester.pumpWidget(host(controller, chat(answer: 2600)));
      expect(
        controller.offset,
        end,
        reason: 'touch-down before the queued frame',
      );
      await finger.up();
      await tester.pumpAndSettle();
      controller.followAfterLayout(within: 100);
      await tester.pumpWidget(host(controller, chat(answer: 2900)));
      expect(controller.offset, end, reason: 'reading older messages');
    },
  );

  testWidgets('a lazy list of uneven messages still finds the prompt', (
    tester,
  ) async {
    final children = [
      for (var i = 0; i < 300; i++) item(60 + (i % 9) * 45),
      item(80),
      item(6000),
    ];
    final controller = await open(tester, children, anchor: 300);
    var top = 20.0;
    for (var i = 0; i < 300; i++) {
      top += 60 + (i % 9) * 45;
    }
    expect(controller.offset, top - 12);
  });

  testWidgets('an exchange too long to keep built opens at the bottom', (
    tester,
  ) async {
    final controller = await open(tester, chat(answer: 40000), anchor: 10);
    expect(controller.offset, controller.position.maxScrollExtent);
  });

  testWidgets('later updates never move the scroll', (tester) async {
    final controller = ScrollController();
    addTearDown(controller.dispose);
    Widget host(List<Widget> children) => MaterialApp(
      home: Scaffold(
        body: SizedBox(
          height: 600,
          child: ConversationList(
            controller: controller,
            anchorIndex: 10,
            children: children,
          ),
        ),
      ),
    );
    await tester.pumpWidget(host(chat(answer: 2000)));
    await tester.pumpAndSettle();
    expect(controller.offset, 1008);
    // Streaming grows the answer and a new message arrives below it.
    await tester.pumpWidget(host([...chat(answer: 2600), item(300)]));
    await tester.pumpAndSettle();
    expect(controller.offset, 1008);
  });

  testWidgets('the keyboard keeps the last lines in view', (tester) async {
    final children = chat(answer: 2000);
    final controller = await open(tester, children, insets: floating);
    await keyboard(
      tester,
      controller,
      children,
      check: () =>
          expect(controller.offset, controller.position.maxScrollExtent),
    );
  });

  testWidgets('the keyboard leaves an older message where it was', (
    tester,
  ) async {
    final children = chat(answer: 2000);
    final controller = await open(tester, children, insets: floating);
    controller.jumpTo(500);
    await tester.pump();
    await keyboard(
      tester,
      controller,
      children,
      check: () => expect(controller.offset, 500),
    );
  });

  testWidgets('Vai in fondo shows far from the end and reaches it', (
    tester,
  ) async {
    final children = [
      for (var i = 0; i < 300; i++) item(60 + (i % 9) * 45),
      item(80),
      item(900),
    ];
    final controller = await open(tester, children, insets: floating);
    expect(latest, findsNothing);
    controller.jumpTo(controller.offset - 200);
    await tester.pumpAndSettle();
    expect(latest, findsNothing, reason: 'just above the end');
    controller.jumpTo(0);
    await tester.pumpAndSettle();
    await tester.tap(latest);
    await tester.pumpAndSettle();
    expect(controller.offset, controller.position.maxScrollExtent);
    expect(latest, findsNothing);
  });
}

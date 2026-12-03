import 'package:aurachat_mobile/markdown_table.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:markdown/markdown.dart' as md;

md.Element table(String source) {
  final nodes = md.Document(
    extensionSet: md.ExtensionSet.gitHubFlavored,
    blockSyntaxes: markdownTableSyntaxes,
    encodeHtml: false,
  ).parseLines(source.split('\n'));
  return (nodes.single as md.Element).children!.single as md.Element;
}

void main() {
  test('tables copy as WhatsApp messages', () {
    expect(
      tableMessage(
        table(
          '| # | Passo | Nota | Stato |\n| --- | --- | --- | --- |\n'
          '| 1 | Bozza? | Sì, *davvero* [doc](https://e.com) | ~~vecchio~~ `ok` |\n'
          '| 2 | Pubblica | | fatto |',
        ),
      ),
      '*1. Bozza?*\n_Nota:_ Sì, _davvero_ doc (https://e.com)\n'
      '_Stato:_ ~vecchio~ `ok`\n\n*2. Pubblica*\n_Stato:_ fatto',
    );
    expect(
      tableMessage(
        table('| File | Stato |\n| --- | --- |\n| chat.js | pronto |'),
      ),
      '*chat.js*: pronto',
    );
  });

  testWidgets('Markdown tables render one card per row and copy', (
    tester,
  ) async {
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String;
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
          body: MarkdownBody(
            data:
                'Prima\n\n| # | Passo | Stato |\n| --- | --- | --- |\n'
                '| 1 | Bozza | da rivedere con il team |\n| 2 | Pubblica | fatto |',
            selectable: true,
            blockSyntaxes: markdownTableSyntaxes,
            builders: markdownTableBuilders,
          ),
        ),
      ),
    );

    expect(find.byType(MarkdownTable), findsOneWidget);
    expect(find.byType(Table), findsNothing);
    expect(find.text('# · Passo · Stato'), findsOneWidget);
    expect(find.text('1  Bozza'), findsOneWidget);
    expect(find.text('2  Pubblica'), findsOneWidget);

    await tester.tap(find.widgetWithIcon(RDButton, Icons.copy_rounded));
    await tester.pump();
    expect(copied, '*1. Bozza*: da rivedere con il team\n*2. Pubblica*: fatto');
    expect(find.text('Tabella copiata'), findsOneWidget);
  });
}

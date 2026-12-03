import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:markdown/markdown.dart' as md;

import 'ui.dart';

// A phone is too narrow for a grid, so every row becomes a card. The package
// always rebuilds a `table` itself, so the syntax wraps it in a tag it leaves
// to the builder below.
final markdownTableSyntaxes = <md.BlockSyntax>[const _RowCardsSyntax()];
final markdownTableBuilders = <String, MarkdownElementBuilder>{
  'aura-table': _RowCardsBuilder(),
};

class _RowCardsSyntax extends md.TableSyntax {
  const _RowCardsSyntax();

  @override
  md.Node? parse(md.BlockParser parser) {
    final table = super.parse(parser);
    return table == null ? null : md.Element('aura-table', [table]);
  }
}

class _RowCardsBuilder extends MarkdownElementBuilder {
  @override
  bool isBlockElement() => true;

  @override
  Widget? visitElementAfterWithContext(
    BuildContext context,
    md.Element element,
    TextStyle? preferredStyle,
    TextStyle? parentStyle,
  ) {
    final table = element.children?.whereType<md.Element>().firstOrNull;
    return table == null ? null : MarkdownTable(table: table);
  }
}

final _space = RegExp(r'\s+');
String _plain(md.Element? cell) =>
    cell?.textContent.replaceAll(_space, ' ').trim() ?? '';

// Same rules as tableMessage in desktop/ui/app.js.
class _Shape {
  _Shape(md.Element table)
    : heads = (_rows(table, 'thead').firstOrNull ?? []).map(_plain).toList(),
      rows = _rows(table, 'tbody') {
    final indexCell = RegExp(r'^#?\d{1,3}[.)°]?$');
    index =
        rows.isNotEmpty &&
        rows.first.length > 2 &&
        rows.every((cells) => indexCell.hasMatch(_plain(cells.first)));
  }

  final List<String> heads;
  final List<List<md.Element>> rows;
  late final bool index;

  static List<List<md.Element>> _rows(md.Element table, String part) => [
    for (final section in table.children!.whereType<md.Element>())
      if (section.tag == part)
        for (final row in section.children!.whereType<md.Element>())
          row.children!.whereType<md.Element>().toList(),
  ];

  bool get single => rows.every((cells) => cells.length < 2);
  int get start => index ? 2 : 1;
  String number(List<md.Element> cells) =>
      _plain(cells.first).replaceAll(RegExp(r'^#|[.)°]$'), '');
  md.Element? titleCell(List<md.Element> cells) =>
      index ? cells[1] : cells.firstOrNull;
  String title(List<md.Element> cells) => index
      ? '${number(cells)}. ${_plain(cells[1])}'
      : _plain(cells.firstOrNull);
  List<(String, md.Element)> values(List<md.Element> cells) => [
    for (var col = start; col < cells.length; col++)
      if (_message(cells[col]).isNotEmpty)
        (col < heads.length ? heads[col] : '', cells[col]),
  ];
  // Short key–value tables read best as one line per row.
  bool get compact => rows.every((cells) {
    final list = values(cells);
    if (list.isEmpty) return true;
    final text = _message(list.first.$2);
    return list.length == 1 && text.length <= 40 && !text.contains('\n');
  });
}

String _wrap(String mark, String text) {
  final parts = RegExp(r'^(\s*)([\s\S]*?)(\s*)$').firstMatch(text)!;
  return parts[2]!.isEmpty
      ? text
      : '${parts[1]}$mark${parts[2]}$mark${parts[3]}';
}

String _inline(List<md.Node>? nodes) => [
  for (final node in nodes ?? const <md.Node>[])
    if (node is md.Text)
      node.text.replaceAll(_space, ' ')
    else if (node is md.Element)
      switch (node.tag) {
        'br' => '\n',
        'strong' => _wrap('*', _inline(node.children)),
        'em' => _wrap('_', _inline(node.children)),
        'del' => _wrap('~', _inline(node.children)),
        'code' => '`${node.textContent}`',
        'a'
            when RegExp(
                  r'^https?:',
                  caseSensitive: false,
                ).hasMatch(node.attributes['href'] ?? '') &&
                node.attributes['href'] != _inline(node.children).trim() =>
          '${_inline(node.children)} (${node.attributes['href']})',
        _ => _inline(node.children),
      },
].join();

String _message(md.Element? cell) => _inline(
  cell?.children,
).split('\n').map((line) => line.trim()).join('\n').trim();

/// Plain text in WhatsApp markup: chat apps paste neither HTML nor grids.
String tableMessage(md.Element table) {
  final shape = _Shape(table);
  if (shape.single) {
    return shape.rows
        .map((cells) => '• ${_message(cells.firstOrNull)}')
        .join('\n');
  }
  String heading(List<md.Element> cells) =>
      shape.title(cells).isEmpty ? '' : '*${shape.title(cells)}*';
  if (shape.compact) {
    return shape.rows
        .map((cells) {
          final list = shape.values(cells);
          return [
            heading(cells),
            if (list.isNotEmpty) _message(list.first.$2),
          ].where((part) => part.isNotEmpty).join(': ');
        })
        .join('\n');
  }
  return shape.rows
      .map(
        (cells) => [
          heading(cells),
          for (final (label, cell) in shape.values(cells))
            label.isEmpty ? _message(cell) : '_$label:_ ${_message(cell)}',
        ].where((part) => part.isNotEmpty).join('\n'),
      )
      .join('\n\n');
}

TextSpan _span(List<md.Node>? nodes, TextStyle style) => TextSpan(
  style: style,
  children: [
    for (final node in nodes ?? const <md.Node>[])
      if (node is md.Text)
        TextSpan(text: node.text)
      else if (node is md.Element)
        node.tag == 'br'
            ? const TextSpan(text: '\n')
            : _span(node.children, switch (node.tag) {
                'strong' => style.copyWith(fontWeight: FontWeight.w600),
                'em' => style.copyWith(fontStyle: FontStyle.italic),
                'del' => style.copyWith(decoration: TextDecoration.lineThrough),
                'code' || 'a' => style.copyWith(color: orchid),
                _ => style,
              }),
  ],
);

class MarkdownTable extends StatelessWidget {
  const MarkdownTable({super.key, required this.table});

  final md.Element table;

  static const _value = TextStyle(fontSize: 15, height: 1.45, color: textColor);
  static const _label = TextStyle(fontSize: 13, height: 1.45, color: muted);
  static const _title = TextStyle(
    fontSize: 15,
    height: 1.4,
    fontWeight: FontWeight.w600,
    color: textColor,
  );

  Future<void> _copy(BuildContext context) async {
    await Clipboard.setData(ClipboardData(text: tableMessage(table)));
    if (context.mounted) {
      ScaffoldMessenger.maybeOf(
        context,
      )?.showSnackBar(const SnackBar(content: Text('Tabella copiata')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final shape = _Shape(table);
    Widget row(List<md.Element> cells) {
      final values = shape.values(cells);
      final title = TextSpan(
        children: [
          if (shape.index)
            TextSpan(
              text: '${shape.number(cells)}  ',
              style: _label.copyWith(
                fontSize: 15,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
          _span(shape.titleCell(cells)?.children, _title),
        ],
      );
      if (shape.single) return Text.rich(_span(cells.first.children, _value));
      if (shape.compact) {
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(child: Text.rich(title)),
            if (values.isNotEmpty) ...[
              const SizedBox(width: 12),
              Flexible(
                child: Text.rich(
                  _span(values.first.$2.children, _value),
                  textAlign: TextAlign.end,
                ),
              ),
            ],
          ],
        );
      }
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (shape.title(cells).isNotEmpty) Text.rich(title),
          for (final (label, cell) in values)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text.rich(
                TextSpan(
                  children: [
                    if (label.isNotEmpty)
                      TextSpan(text: '$label  ', style: _label),
                    _span(cell.children, _value),
                  ],
                ),
              ),
            ),
        ],
      );
    }

    return Container(
      key: const ValueKey('markdown-table'),
      width: double.infinity,
      margin: const EdgeInsets.symmetric(vertical: 6),
      decoration: BoxDecoration(
        color: sidebar,
        borderRadius: BorderRadius.circular(16),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 2, 2, 0),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    shape.heads.where((head) => head.isNotEmpty).join(' · '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: _label,
                  ),
                ),
                RDButton.icon(
                  tooltip: 'Copia tabella come messaggio',
                  onPressed: () => _copy(context),
                  icon: const Icon(Icons.copy_rounded, size: 18, color: muted),
                ),
              ],
            ),
          ),
          for (final (i, cells) in shape.rows.indexed) ...[
            if (i > 0) const Divider(height: 1, indent: 14, endIndent: 14),
            Padding(
              padding: const EdgeInsets.fromLTRB(14, 10, 14, 10),
              child: row(cells),
            ),
          ],
          const SizedBox(height: 4),
        ],
      ),
    );
  }
}

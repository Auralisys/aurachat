import 'dart:async';

import 'package:flutter/material.dart';

import 'agent_avatar.dart';
import 'ui.dart';

/// `@` mentions of Super agents and project files (plan §12), as in the
/// mobile prototype: the list above the composer, the chips inside it and the
/// highlighted `@Name` in the sent bubble.
const maxAgentMentions = 6;
const mentionInk = Color(0xffdcc9ff);
const mentionChipColor = Color(0xff3a3542);
const mentionLabelColor = Color(0xff9d97a6);
const _match = Color(0x47bb93fb);

final _atPattern = RegExp(r'(?:^|\s)@([^\s@]{0,40})$');
final _wordChar = RegExp(r'[\w\-]');

/// The `@query` typed right before [cursor], or null when there is none.
String? atQuery(String text, [int? cursor]) {
  final end = cursor == null || cursor < 0 || cursor > text.length
      ? text.length
      : cursor;
  return _atPattern.firstMatch(text.substring(0, end))?.group(1);
}

class ComposerMention {
  const ComposerMention.agent(this.id, this.name)
    : kind = 'agent',
      relative = null;
  const ComposerMention.file(this.id, this.name, {this.relative})
    : kind = 'file';

  /// `agent` or `file`; [id] is the agent id or the file's absolute path.
  final String kind, id, name;
  final String? relative;
  bool get agent => kind == 'agent';
  String get token => '@$name';

  @override
  bool operator ==(Object other) =>
      other is ComposerMention && other.kind == kind && other.id == id;
  @override
  int get hashCode => Object.hash(kind, id);
}

bool agentGone(Map<String, dynamic>? agent) =>
    agent == null || agent['state'] == 'deleted' || agent['deleted_at'] != null;

/// Agents offered after `@`: not deleted, name starting with [query]
/// (case-insensitive), in the sidebar order. Paused ones stay, marked.
List<Map<String, dynamic>> mentionAgents(
  Map<String, Map<String, dynamic>> agents,
  String query,
) {
  final q = query.toLowerCase();
  return [
    for (final entry in agents.entries)
      if (!agentGone(entry.value) &&
          entry.value['name'] is String &&
          (entry.value['name'] as String).trim().isNotEmpty &&
          (entry.value['name'] as String).toLowerCase().startsWith(q))
        {...entry.value, 'id': entry.key},
  ]..sort((a, b) {
    final order = ((a['position'] as num?) ?? 0).compareTo(
      (b['position'] as num?) ?? 0,
    );
    return order != 0
        ? order
        : a['name'].toString().compareTo(b['name'].toString());
  });
}

/// Project files whose name starts with [query], from `project_paths`.
List<Map<String, dynamic>> mentionFiles(List<Map> files, String query) {
  final q = query.toLowerCase();
  return [
    for (final file in files)
      if (file['path'] is String &&
          file['name'] is String &&
          (file['name'] as String).toLowerCase().startsWith(q))
        Map<String, dynamic>.from(file),
  ];
}

int _token(String text, String token, [int from = 0]) {
  var i = text.indexOf(token, from);
  while (i >= 0) {
    final end = i + token.length;
    final starts = i == 0 || text[i - 1].trim().isEmpty;
    final ends = end == text.length || !_wordChar.hasMatch(text[end]);
    if (starts && ends) return i;
    i = text.indexOf(token, i + 1);
  }
  return -1;
}

/// Mentions of [pool] still present as `@Name` in [text], in text order.
List<ComposerMention> activeMentions(
  String text,
  Iterable<ComposerMention> pool,
) {
  final found = <(int, ComposerMention)>[];
  for (final mention in pool.toSet()) {
    final at = _token(text, mention.token);
    if (at >= 0) found.add((at, mention));
  }
  found.sort((a, b) => a.$1.compareTo(b.$1));
  return [for (final (_, m) in found) m];
}

typedef MentionDraft = ({
  String content,
  List<String> agentIds,
  List<String> paths,
});

/// What is sent: `@Name` stays for agents, `@file` becomes the file's
/// absolute path, as the desktop inserts it.
MentionDraft buildMentionDraft(String text, Iterable<ComposerMention> pool) {
  final active = activeMentions(text, pool);
  final agentIds = <String>[];
  for (final m in active) {
    if (m.agent && !agentIds.contains(m.id)) agentIds.add(m.id);
  }
  final files = active.where((m) => !m.agent).toList()
    ..sort((a, b) => b.name.length.compareTo(a.name.length));
  final out = StringBuffer();
  final paths = <String>[];
  var i = 0;
  while (i < text.length) {
    ComposerMention? hit;
    if (text[i] == '@') {
      for (final file in files) {
        if (_token(text, file.token, i) == i) {
          hit = file;
          break;
        }
      }
    }
    if (hit == null) {
      out.write(text[i]);
      i++;
      continue;
    }
    out.write(hit.id);
    if (!paths.contains(hit.id)) paths.add(hit.id);
    i += hit.token.length;
  }
  return (
    content: out.toString(),
    agentIds: agentIds.take(maxAgentMentions).toList(),
    paths: paths,
  );
}

/// Request fields for a chat: `mentions` (≤6, deduplicated) and file paths as
/// `pastes` ranges with `kind: 'file'`, in UTF-16 offsets like the desktop.
Map<String, dynamic> mentionPayload(
  String content, {
  List<String> agentIds = const [],
  List<String> paths = const [],
  bool withMentions = true,
}) {
  final ranges = <(int, int)>[];
  for (final path in paths.toSet()) {
    if (path.isEmpty) continue;
    var i = content.indexOf(path);
    while (i >= 0) {
      ranges.add((i, i + path.length));
      i = content.indexOf(path, i + path.length);
    }
  }
  ranges.sort(
    (a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : b.$2.compareTo(a.$2),
  );
  final pastes = <Map<String, dynamic>>[];
  var end = 0;
  for (final (s, e) in ranges) {
    if (s < end) continue;
    pastes.add({'start': s, 'end': e, 'kind': 'file'});
    end = e;
  }
  final ids = agentIds.toSet().take(maxAgentMentions).toList();
  return {
    if (withMentions && ids.isNotEmpty)
      'mentions': [
        for (final id in ids) {'kind': 'agent', 'agent_id': id},
      ],
    if (pastes.isNotEmpty) 'pastes': pastes,
  };
}

/// Replaces the `@query` before the cursor with `@Name `.
void insertMention(TextEditingController controller, ComposerMention mention) {
  final text = controller.text;
  var cursor = controller.selection.baseOffset;
  if (cursor < 0 || cursor > text.length) cursor = text.length;
  final query = atQuery(text, cursor);
  final start = query == null ? cursor : cursor - query.length - 1;
  var after = text.substring(cursor);
  if (after.startsWith(' ')) after = after.substring(1);
  final insert = '${mention.token} ';
  final next = text.substring(0, start) + insert + after;
  controller.value = TextEditingValue(
    text: next,
    selection: TextSelection.collapsed(offset: start + insert.length),
  );
}

/// The «Menziona» row of the + sheet: starts an `@` at the cursor.
void startMention(TextEditingController controller) {
  final text = controller.text;
  var cursor = controller.selection.baseOffset;
  if (cursor < 0 || cursor > text.length) cursor = text.length;
  final before = text.substring(0, cursor);
  final insert = before.isEmpty || before.endsWith(' ') || before.endsWith('\n')
      ? '@'
      : ' @';
  controller.value = TextEditingValue(
    text: before + insert + text.substring(cursor),
    selection: TextSelection.collapsed(offset: cursor + insert.length),
  );
}

/// The ✕ of a chip: removes its `@Name` (and one following space).
void removeMention(TextEditingController controller, ComposerMention mention) {
  final text = controller.text;
  final at = _token(text, mention.token);
  if (at < 0) return;
  var end = at + mention.token.length;
  if (end < text.length && text[end] == ' ') end++;
  final next = text.substring(0, at) + text.substring(end);
  controller.value = TextEditingValue(
    text: next,
    selection: TextSelection.collapsed(offset: at),
  );
}

typedef PathFetcher =
    Future<List<Map<String, dynamic>>> Function(String query, String project);

/// `project_paths` lookups for the `@` list: debounced, and a reply to an
/// older query never replaces a newer one.
class ProjectPathSearch extends ChangeNotifier {
  ProjectPathSearch(
    this.fetch, {
    this.delay = const Duration(milliseconds: 150),
  });
  final PathFetcher fetch;
  final Duration delay;
  Timer? _timer;
  int _sequence = 0;
  bool _disposed = false;
  String? query, project;
  List<Map<String, dynamic>> files = const [];
  bool loading = false;

  void update(String? query, String? project) {
    if (query == this.query && project == this.project) return;
    if (project != this.project) files = const [];
    this.query = query;
    this.project = project;
    _timer?.cancel();
    final sequence = ++_sequence;
    if (query == null || project == null) {
      files = const [];
      loading = false;
      notifyListeners();
      return;
    }
    loading = true;
    notifyListeners();
    _timer = Timer(delay, () async {
      List<Map<String, dynamic>> result;
      try {
        result = await fetch(query, project);
      } catch (_) {
        result = const [];
      }
      if (_disposed || sequence != _sequence) return;
      files = result;
      loading = false;
      notifyListeners();
    });
  }

  @override
  void dispose() {
    _disposed = true;
    _timer?.cancel();
    super.dispose();
  }
}

/// Text with the matched prefix marked, like the prototype's `<mark>`.
Widget _matched(String name, String query, TextStyle style) {
  final n = query.length.clamp(0, name.length);
  return Text.rich(
    TextSpan(
      style: style,
      children: [
        if (n > 0)
          TextSpan(
            text: name.substring(0, n),
            style: const TextStyle(backgroundColor: _match),
          ),
        TextSpan(text: name.substring(n)),
      ],
    ),
    maxLines: 1,
    overflow: TextOverflow.ellipsis,
  );
}

/// The `@` list: «Super agents» first, then «File di {progetto}».
class MentionList extends StatelessWidget {
  const MentionList({
    super.key,
    required this.query,
    required this.agents,
    required this.onPick,
    this.files = const [],
    this.projectName,
    this.loading = false,
  });
  final String query;
  final Map<String, Map<String, dynamic>> agents;
  final List<Map> files;

  /// Null outside a project: no file section.
  final String? projectName;
  final bool loading;
  final ValueChanged<ComposerMention> onPick;

  @override
  Widget build(BuildContext context) {
    final people = mentionAgents(agents, query);
    final paths = projectName == null
        ? const <Map<String, dynamic>>[]
        : mentionFiles(files, query);
    const nameStyle = TextStyle(
      fontSize: 15,
      height: 1.3,
      fontWeight: FontWeight.w600,
      color: textColor,
    );
    const subStyle = TextStyle(fontSize: 13, height: 1.3, color: muted);
    Widget label(String text) => Padding(
      padding: const EdgeInsets.fromLTRB(10, 8, 10, 2),
      child: Text(
        text,
        style: const TextStyle(
          fontSize: 13,
          fontWeight: FontWeight.w600,
          color: mentionLabelColor,
        ),
      ),
    );
    Widget row({
      required Key key,
      required Widget leading,
      required String name,
      required String subtitle,
      required String semantics,
      required VoidCallback onTap,
    }) => Semantics(
      key: key,
      button: true,
      label: semantics,
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 52),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            child: Row(
              children: [
                leading,
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      _matched(name, query, nameStyle),
                      if (subtitle.isNotEmpty)
                        Text(
                          subtitle,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: subStyle,
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    final children = <Widget>[
      if (people.isNotEmpty) label('Super agents'),
      for (final agent in people)
        () {
          final name = (agent['name'] as String).trim();
          final role = (agent['role'] ?? '').toString().trim();
          final paused = agent['state'] == 'paused';
          final sub = paused
              ? ['In pausa', if (role.isNotEmpty) role].join(' · ')
              : role;
          return row(
            key: ValueKey('mention-agent-${agent['id']}'),
            leading: AgentAvatar(
              AgentLook.of(agent, fallbackName: 'Agente'),
              size: 36,
              paused: paused,
            ),
            name: name,
            subtitle: sub,
            semantics: [name, if (sub.isNotEmpty) sub].join(', '),
            onTap: () =>
                onPick(ComposerMention.agent(agent['id'] as String, name)),
          );
        }(),
      if (paths.isNotEmpty) label('File di $projectName'),
      for (final file in paths)
        row(
          key: ValueKey('mention-file-${file['path']}'),
          leading: Container(
            width: 40,
            height: 40,
            decoration: const BoxDecoration(
              color: input,
              shape: BoxShape.circle,
            ),
            child: const Icon(
              Icons.description_outlined,
              size: 20,
              color: orchid,
            ),
          ),
          name: file['name'] as String,
          subtitle: (file['relative'] ?? '').toString(),
          semantics: 'File ${file['name']}',
          onTap: () => onPick(
            ComposerMention.file(
              file['path'] as String,
              file['name'] as String,
              relative: file['relative']?.toString(),
            ),
          ),
        ),
    ];
    if (children.isEmpty) {
      children.add(
        loading && projectName != null
            ? const Padding(
                padding: EdgeInsets.all(18),
                child: Center(
                  child: SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  ),
                ),
              )
            : Padding(
                padding: const EdgeInsets.all(18),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const Text(
                      'Nessun risultato',
                      style: TextStyle(
                        fontSize: 17,
                        fontWeight: FontWeight.w600,
                        color: textColor,
                      ),
                    ),
                    const SizedBox(height: 6),
                    Text(
                      'Nessun agente o file inizia con «@$query».',
                      textAlign: TextAlign.center,
                      style: const TextStyle(fontSize: 14, color: muted),
                    ),
                  ],
                ),
              ),
      );
    }
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Material(
        key: const ValueKey('mention-list'),
        color: panel,
        elevation: 12,
        shadowColor: Colors.black,
        borderRadius: BorderRadius.circular(20),
        clipBehavior: Clip.antiAlias,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxHeight: 272),
          child: Semantics(
            label: 'Menziona',
            container: true,
            child: ListView(
              shrinkWrap: true,
              padding: const EdgeInsets.all(6),
              children: children,
            ),
          ),
        ),
      ),
    );
  }
}

/// [MentionList] while an `@query` is being typed in the focused composer.
class MentionPicker extends StatelessWidget {
  const MentionPicker({
    super.key,
    required this.controller,
    required this.focus,
    required this.agents,
    required this.search,
    required this.onPick,
    required this.enabled,
    this.projectName,
  });
  final TextEditingController controller;
  final FocusNode focus;
  final Map<String, Map<String, dynamic>> agents;
  final ProjectPathSearch search;
  final ValueChanged<ComposerMention> onPick;
  final bool enabled;
  final String? projectName;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([controller, focus, search]),
    builder: (context, _) {
      final query = atQuery(controller.text, controller.selection.baseOffset);
      if (!enabled || !focus.hasFocus || query == null) {
        return const SizedBox.shrink();
      }
      // Taps on the list must not count as "outside" the text field, which
      // would close the keyboard and the list before the tap lands.
      return TextFieldTapRegion(
        child: MentionList(
          query: query,
          agents: agents,
          files: search.query == null ? const [] : search.files,
          loading: search.loading,
          projectName: projectName,
          onPick: onPick,
        ),
      );
    },
  );
}

/// Chips above the text: the agents and files mentioned, each with ✕.
class MentionChips extends StatelessWidget {
  const MentionChips({
    super.key,
    required this.mentions,
    required this.agents,
    required this.onRemove,
  });
  final List<ComposerMention> mentions;
  final Map<String, Map<String, dynamic>> agents;
  final ValueChanged<ComposerMention> onRemove;

  @override
  Widget build(BuildContext context) {
    if (mentions.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.fromLTRB(6, 4, 6, 0),
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          for (final mention in mentions)
            () {
              final agent = mention.agent ? agents[mention.id] : null;
              final gone = mention.agent && agentGone(agent);
              final paused = agent?['state'] == 'paused';
              final note = gone
                  ? 'eliminato'
                  : paused
                  ? 'in pausa'
                  : null;
              return Container(
                key: ValueKey('mention-chip-${mention.kind}-${mention.id}'),
                constraints: const BoxConstraints(minHeight: 48),
                padding: const EdgeInsets.fromLTRB(14, 2, 0, 2),
                decoration: BoxDecoration(
                  color: mentionChipColor,
                  borderRadius: BorderRadius.circular(16),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (mention.agent)
                      AgentAvatar(
                        AgentLook.of(
                          agent ?? {'name': mention.name},
                          fallbackName: mention.name,
                        ),
                        size: 24,
                        paused: paused || gone,
                      )
                    else
                      const Icon(
                        Icons.description_outlined,
                        size: 18,
                        color: muted,
                      ),
                    const SizedBox(width: 8),
                    Flexible(
                      child: Text.rich(
                        TextSpan(
                          text: mention.name,
                          children: [
                            if (note != null)
                              TextSpan(
                                text: ' · $note',
                                style: const TextStyle(color: muted),
                              ),
                          ],
                        ),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(fontSize: 14, color: textColor),
                      ),
                    ),
                    IconButton(
                      tooltip: 'Togli ${mention.name}',
                      onPressed: () => onRemove(mention),
                      color: muted,
                      style: IconButton.styleFrom(
                        minimumSize: const Size(48, 48),
                        padding: EdgeInsets.zero,
                      ),
                      icon: const Icon(Icons.close_rounded, size: 20),
                    ),
                  ],
                ),
              );
            }(),
        ],
      ),
    );
  }
}

/// Names of the agents a sent user message mentioned (`mentions`).
List<String> mentionedNames(
  Object? mentions,
  Map<String, Map<String, dynamic>> agents,
) => [
  if (mentions is List)
    for (final m in mentions.whereType<Map>())
      if (m['kind'] == 'agent' &&
          agents[m['agent_id']]?['name'] is String &&
          (agents[m['agent_id']]!['name'] as String).trim().isNotEmpty)
        (agents[m['agent_id']]!['name'] as String).trim(),
];

/// The bubble text with each `@Name` of [names] as a pill (`.mnp`).
List<InlineSpan> mentionSpans(String content, List<String> names) {
  final tokens = names.map((n) => '@$n').toSet().toList()
    ..sort((a, b) => b.length.compareTo(a.length));
  final spans = <InlineSpan>[];
  final plain = StringBuffer();
  var i = 0;
  while (i < content.length) {
    String? hit;
    if (content[i] == '@') {
      for (final token in tokens) {
        if (_token(content, token, i) == i) {
          hit = token;
          break;
        }
      }
    }
    if (hit == null) {
      plain.write(content[i]);
      i++;
      continue;
    }
    if (plain.isNotEmpty) {
      spans.add(TextSpan(text: plain.toString()));
      plain.clear();
    }
    spans.add(
      WidgetSpan(
        alignment: PlaceholderAlignment.middle,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          decoration: BoxDecoration(
            color: Colors.white.withValues(alpha: .12),
            borderRadius: BorderRadius.circular(8),
          ),
          child: Text(
            hit,
            style: const TextStyle(
              fontSize: 16,
              height: 1.5,
              fontWeight: FontWeight.w600,
              color: mentionInk,
            ),
          ),
        ),
      ),
    );
    i += hit.length;
  }
  if (plain.isNotEmpty) spans.add(TextSpan(text: plain.toString()));
  return spans;
}

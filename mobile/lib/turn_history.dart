import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';

import 'agent_avatar.dart';
import 'agent_sessions.dart' show englishSessions;
import 'markdown_table.dart';
import 'message_images.dart';
import 'ui.dart';

/// Assistant body only. Keep MessageView's padding and user bubble unchanged.
/// Offsets use UTF-16 units, matching desktop JavaScript's string slicing.
class TurnHistory extends StatelessWidget {
  const TurnHistory({
    super.key,
    required this.message,
    this.live = false,
    this.onStopAgent,
    this.onStopShell,
    this.onOpenAgentChat,
  });

  final Map<String, dynamic> message;
  final bool live;
  final ValueChanged<String>? onStopAgent, onStopShell;

  /// Opens a mentioned agent's direct chat from its `agent_reply` card.
  final ValueChanged<String>? onOpenAgentChat;

  @override
  Widget build(BuildContext context) {
    final content = message['content'] is String
        ? message['content'] as String
        : '';
    final events =
        (message['activity'] is List ? message['activity'] as List : const [])
            .whereType<Map>()
            .where(
              (e) => const [
                'reasoning',
                'tool',
                'agent',
                'approval',
                'card',
              ].contains(e['kind']),
            )
            .toList();
    // Older snapshots supply aggregate reasoning without positional events.
    // Never duplicate that aggregate or infer reasoning from tool summaries.
    final reasoning = message['reasoning'] ?? message['reasoning_content'];
    if (!events.any((e) => e['kind'] == 'reasoning') &&
        reasoning is String &&
        reasoning.trim().isNotEmpty) {
      events.insert(0, {'kind': 'reasoning', 'text': reasoning, 'offset': 0});
    }
    final parts = <Widget>[];
    var cursor = 0;
    var groupOffset = 0;
    var group = <Map>[];
    void prose(int end) {
      if (end == cursor) return;
      parts.add(
        MarkdownBody(
          key: ValueKey('text-$cursor'),
          data: content.substring(cursor, end),
          selectable: true,
          blockSyntaxes: markdownTableSyntaxes,
          builders: markdownTableBuilders,
          styleSheet: MarkdownStyleSheet(
            p: const TextStyle(fontSize: 16, height: 1.6, color: textColor),
            code: const TextStyle(color: orchid, fontSize: 14),
            blockquoteDecoration: BoxDecoration(
              color: panel,
              borderRadius: BorderRadius.circular(12),
            ),
            codeblockDecoration: BoxDecoration(
              color: sidebar,
              borderRadius: BorderRadius.circular(12),
            ),
          ),
        ),
      );
    }

    void flush() {
      if (group.isEmpty) return;
      parts.add(
        _HistoryGroup(
          key: ValueKey('group-$groupOffset'),
          events: group,
          live: live && groupOffset >= content.length,
          liveSnapshot: live,
          onStopAgent: onStopAgent,
          onStopShell: onStopShell,
        ),
      );
      group = <Map>[];
    }

    for (final event in events) {
      final raw = event['offset'];
      var position = (raw is num && raw.isFinite ? raw.toInt() : 0).clamp(
        cursor,
        content.length,
      );
      // Malformed offsets must not split an emoji's surrogate pair.
      if (position > 0 &&
          position < content.length &&
          content.codeUnitAt(position - 1) >= 0xd800 &&
          content.codeUnitAt(position - 1) <= 0xdbff &&
          content.codeUnitAt(position) >= 0xdc00 &&
          content.codeUnitAt(position) <= 0xdfff) {
        position++;
      }
      if (position > cursor) {
        flush();
        prose(position);
        cursor = position;
      }
      // Cards (contracts §4.6) stand alone at their offset, as on desktop;
      // the phone shows every type with the `title`/`text` fallback.
      if (event['kind'] == 'card') {
        if (event['id'] is! String) continue;
        flush();
        final card = event['card'];
        parts.add(
          card is Map && card['type'] == 'agent_reply'
              ? AgentReplyCard(
                  key: ValueKey('card-${event['id']}'),
                  card: card,
                  onOpenChat: onOpenAgentChat,
                )
              : InlineCard(
                  key: ValueKey('card-${event['id']}'),
                  event: event,
                  onOpenChat: onOpenAgentChat,
                ),
        );
        continue;
      }
      if (group.isEmpty) groupOffset = position;
      group.add(event);
    }
    flush();
    prose(content.length);
    if (message['truncated'] == true) {
      parts.add(
        const Padding(
          padding: EdgeInsets.symmetric(vertical: 12),
          child: Text(
            'Anteprima live ridotta. La cronologia completa sarà disponibile a fine turno.',
            style: TextStyle(color: muted, fontSize: 13, height: 1.5),
          ),
        ),
      );
    }
    if (live && events.isEmpty) {
      parts.add(
        const Padding(
          padding: EdgeInsets.symmetric(vertical: 12),
          child: Text('In corso…', style: TextStyle(color: muted)),
        ),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: parts,
    );
  }
}

class _HistoryGroup extends StatelessWidget {
  const _HistoryGroup({
    super.key,
    required this.events,
    required this.live,
    required this.liveSnapshot,
    this.onStopAgent,
    this.onStopShell,
  });
  final List<Map> events;
  final bool live;
  final bool liveSnapshot;
  final ValueChanged<String>? onStopAgent, onStopShell;

  @override
  Widget build(BuildContext context) => _Disclosure(
    title: 'Attività · ${events.length}${live ? ' · In corso' : ''}',
    icon: Icons.history_rounded,
    initiallyExpanded: live,
    children: [
      for (var i = 0; i < events.length; i++)
        _HistoryStep(
          key: ValueKey(events[i]['id'] ?? 'step-$i'),
          event: events[i],
          live: liveSnapshot,
          onStopAgent: onStopAgent,
          onStopShell: onStopShell,
        ),
    ],
  );
}

class _HistoryStep extends StatelessWidget {
  const _HistoryStep({
    super.key,
    required this.event,
    required this.live,
    this.onStopAgent,
    this.onStopShell,
  });
  final Map event;
  final bool live;
  final ValueChanged<String>? onStopAgent, onStopShell;

  @override
  Widget build(BuildContext context) {
    final kind = event['kind'];
    final action = event['action'];
    final title =
        event['title'] ??
        switch (kind) {
          'reasoning' => 'Ragionamento',
          'agent' => 'Agente',
          'approval' => 'Approvazione',
          _ =>
            _actionLabels[action] ?? (action is String ? action : 'Strumento'),
        };
    final status = switch (event['status']) {
      'running' => 'In corso',
      'reviewing' => 'In revisione',
      'waiting' || 'pending' => 'In attesa',
      'completed' => 'Completato',
      'approved' => 'Approvato',
      'denied' => 'Negato',
      'failed' => 'Errore',
      'cancelled' || 'stopped' => 'Interrotto',
      final String value => value,
      _ => '',
    };
    final nested = kind == 'agent';
    final running = live && event['status'] == 'running';
    final agentId = event['id'];
    final shellId = _shellId(event);
    final images = messageImages(event['images']);
    return _Disclosure(
      title: '$title${status.isEmpty ? '' : ' · $status'}',
      icon: switch (kind) {
        'reasoning' => Icons.psychology_outlined,
        'agent' => Icons.smart_toy_outlined,
        'approval' => Icons.verified_user_outlined,
        _ => Icons.terminal_rounded,
      },
      children: [
        if (running &&
            nested &&
            onStopAgent != null &&
            agentId is String &&
            agentId.isNotEmpty)
          RDButton.text(
            onPressed: () => onStopAgent!(agentId),
            style: TextButton.styleFrom(minimumSize: const Size(48, 48)),
            child: const Text('Interrompi agente'),
          ),
        if (running &&
            kind == 'tool' &&
            onStopShell != null &&
            const [
              'execute_project_command',
              'inspect_project_command',
              'stop_project_command',
            ].contains(action) &&
            shellId != null)
          RDButton.text(
            onPressed: () => onStopShell!(shellId),
            style: TextButton.styleFrom(minimumSize: const Size(48, 48)),
            child: const Text('Interrompi comando'),
          ),
        if (kind == 'reasoning')
          _Detail(value: event['text'])
        else ...[
          for (final field in const {
            'task': 'Compito',
            'model': 'Modello',
            'command': 'Comando',
            'path': 'Percorso',
            'summary': 'Riepilogo',
            'reason': 'Motivo',
            'arguments': 'Argomenti',
            'output': 'Output',
            'result': 'Risultato',
            'error': 'Errore',
          }.entries)
            if (event[field.key] != null)
              _Detail(label: field.value, value: event[field.key]),
          if (kind == 'approval') _Detail(label: 'Azione', value: action),
          if (images.isNotEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: MessageImages(
                images: images,
                alignment: WrapAlignment.start,
              ),
            ),
          if (nested)
            TurnHistory(
              message: Map<String, dynamic>.from(event),
              live: live && event['status'] == 'running',
              onStopAgent: onStopAgent,
              onStopShell: onStopShell,
            ),
        ],
      ],
    );
  }
}

String? _shellId(Map event) {
  Object? output = event['output'];
  if (output is String) {
    try {
      output = jsonDecode(output);
    } on FormatException {
      output = null;
    }
  }
  final id =
      event['shell_id'] ??
      (output is Map ? output['shell_id'] ?? output['id'] : null);
  return id is String && id.isNotEmpty ? id : null;
}

class _Disclosure extends StatelessWidget {
  const _Disclosure({
    required this.title,
    required this.icon,
    required this.children,
    this.initiallyExpanded = false,
  });
  final String title;
  final IconData icon;
  final List<Widget> children;
  final bool initiallyExpanded;

  @override
  Widget build(BuildContext context) => RDDisclosure(
    initiallyExpanded: initiallyExpanded,
    minTileHeight: 48,
    tilePadding: EdgeInsets.zero,
    childrenPadding: const EdgeInsets.only(left: 16, bottom: 8),
    leading: Icon(icon, size: 20, color: muted),
    title: Text(title, style: const TextStyle(color: muted, fontSize: 13)),
    children: children,
  );
}

class _Detail extends StatelessWidget {
  const _Detail({this.label, required this.value});
  final String? label;
  final Object? value;

  @override
  Widget build(BuildContext context) {
    if (value == null || value == '') return const SizedBox.shrink();
    final text = value is String
        ? value as String
        : const JsonEncoder.withIndent('  ').convert(value);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (label != null)
            Text(label!, style: const TextStyle(color: muted, fontSize: 12)),
          SelectableText(
            text,
            style: const TextStyle(fontSize: 13, height: 1.5),
          ),
        ],
      ),
    );
  }
}

const _actionLabels = {
  'read_project_file': 'Leggi file',
  'list_project_files': 'Elenca file',
  'search_project_files': 'Cerca nei file',
  'write_project_file': 'Scrivi file',
  'edit_project_file': 'Modifica file',
  'execute_project_command': 'Esegui comando',
  'inspect_project_command': 'Controlla comando',
  'list_project_commands': 'Elenca comandi',
  'stop_project_command': 'Interrompi comando',
  'find_project_files': 'Trova file',
  'view_project_image': 'Guarda immagine',
  'list_windows': 'Elenca finestre',
  'inspect_window': 'Leggi controlli finestra',
  'list_computer_apps': 'Cerca applicazioni',
  'screenshot_computer': 'Screenshot del computer',
  'computer_action': 'Usa il computer',
  'create_subagent': 'Crea agente',
  'update_plan': 'Aggiorna il piano',
  'message_chat': 'Messaggio a una chat collegata',
  'ask_chat': 'Domanda a una chat collegata',
  'compact_context': 'Compattazione conversazione',
  'list_browser_tabs': 'Elenca schede del browser',
  'open_browser_tab': 'Apri pagina',
  'read_browser_tab': 'Leggi pagina',
  'interact_browser_tab': 'Usa la pagina',
  'inspect_browser_tab': 'Controlla la pagina',
  'run_browser_steps': 'Sequenza nella pagina',
  'list_chrome_tabs': 'Elenca schede di Chrome',
  'open_chrome_tab': 'Apri pagina in Chrome',
  'read_chrome_tab': 'Leggi pagina in Chrome',
  'interact_chrome_tab': 'Usa la pagina in Chrome',
};

/// A Super agents card (dossier, report, proposal…) as its readable
/// fallback: bold `title`, then `text` or `summary`. The actions live on
/// the PC, where the typed renderers are.
class InlineCard extends StatelessWidget {
  const InlineCard({super.key, required this.event, this.onOpenChat});
  final Map event;
  final ValueChanged<String>? onOpenChat;

  @override
  Widget build(BuildContext context) {
    final card = event['card'] is Map ? event['card'] as Map : const {};
    String field(String key) => card[key] is String ? card[key] as String : '';
    final title = field('title');
    final text = field('text').isNotEmpty ? field('text') : field('summary');
    return Container(
      margin: const EdgeInsets.symmetric(vertical: 8),
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 14),
      decoration: BoxDecoration(
        color: panel,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: input),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (title.isNotEmpty)
            Text(
              title,
              style: const TextStyle(
                fontWeight: FontWeight.w600,
                fontSize: 15,
                height: 1.4,
                color: textColor,
              ),
            ),
          if (title.isNotEmpty && text.isNotEmpty) const SizedBox(height: 4),
          if (text.isNotEmpty)
            Text(
              text,
              style: const TextStyle(color: muted, fontSize: 14, height: 1.5),
            ),
          if (card['type'] == 'agent_project_chat' &&
              field('conversation_id').isNotEmpty)
            RDButton.text(
              onPressed: onOpenChat == null
                  ? null
                  : () => onOpenChat!(field('conversation_id')),
              child: Text(englishSessions(context) ? 'Open chat' : 'Apri chat'),
            ),
        ],
      ),
    );
  }
}

/// A mentioned Super agent's answer in the same chat (`agent_reply`, plan
/// §12; `.agm` in the prototype): avatar and role, the text or the outcome,
/// then a link to the agent's direct chat.
class AgentReplyCard extends StatelessWidget {
  const AgentReplyCard({super.key, required this.card, this.onOpenChat});
  final Map card;
  final ValueChanged<String>? onOpenChat;

  @override
  Widget build(BuildContext context) {
    String field(String key) =>
        card[key] is String ? (card[key] as String).trim() : '';
    final name = field('name').isEmpty ? 'Agente' : field('name');
    final role = field('role');
    final text = field('text');
    final status = field('status');
    final chat = field('conversation_id');
    final note = switch (status) {
      'handed_off' => 'Continua nella sua chat.',
      'paused' => '$name è in pausa: il messaggio è nella sua chat.',
      'deleted' => '$name è stato eliminato.',
      'blocked' => '$name ha esaurito il budget e non può rispondere ora.',
      'failed' =>
        field('error').isEmpty
            ? '$name non è riuscito a rispondere.'
            : '$name non è riuscito a rispondere: ${field('error')}',
      _ => null,
    };
    const prose = TextStyle(fontSize: 16, height: 1.6, color: textColor);
    return Container(
      margin: const EdgeInsets.symmetric(vertical: 8),
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 4),
      decoration: BoxDecoration(
        color: panel,
        borderRadius: BorderRadius.circular(20),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              AgentAvatar(
                AgentLook.of(
                  Map<String, dynamic>.from(card),
                  fallbackName: name,
                ),
                size: 36,
                paused: status == 'paused' || status == 'deleted',
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 15,
                        height: 1.3,
                        fontWeight: FontWeight.w600,
                        color: textColor,
                      ),
                    ),
                    if (role.isNotEmpty)
                      Text(
                        role,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          fontSize: 13,
                          height: 1.3,
                          color: muted,
                        ),
                      ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          if (text.isNotEmpty && status != 'deleted')
            MarkdownBody(
              data: text,
              selectable: true,
              blockSyntaxes: markdownTableSyntaxes,
              builders: markdownTableBuilders,
              styleSheet: MarkdownStyleSheet(
                p: prose,
                code: const TextStyle(color: orchid, fontSize: 14),
                codeblockDecoration: BoxDecoration(
                  color: sidebar,
                  borderRadius: BorderRadius.circular(12),
                ),
              ),
            ),
          if (status == 'running')
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 6),
              child: Row(
                children: [
                  const SizedBox(
                    width: 16,
                    height: 14,
                    child: Center(child: WorkingDots()),
                  ),
                  const SizedBox(width: 8),
                  Flexible(
                    child: Text(
                      '$name sta scrivendo…',
                      style: const TextStyle(color: muted, fontSize: 14),
                    ),
                  ),
                ],
              ),
            ),
          if (note != null)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(
                note,
                key: const ValueKey('agent-reply-note'),
                style: TextStyle(
                  fontSize: 14,
                  height: 1.5,
                  color: status == 'failed' || status == 'blocked'
                      ? const Color(0xfff08a82)
                      : muted,
                ),
              ),
            ),
          if (chat.isNotEmpty && status != 'deleted' && onOpenChat != null)
            RDButton.text(
              key: const ValueKey('agent-reply-open'),
              onPressed: () => onOpenChat!(chat),
              style: TextButton.styleFrom(
                foregroundColor: orchid,
                padding: EdgeInsets.zero,
                minimumSize: const Size(0, 48),
                textStyle: const TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Flexible(child: Text('Apri chat con $name')),
                  const SizedBox(width: 4),
                  const Icon(Icons.chevron_right_rounded, size: 16),
                ],
              ),
            )
          else
            const SizedBox(height: 10),
        ],
      ),
    );
  }
}

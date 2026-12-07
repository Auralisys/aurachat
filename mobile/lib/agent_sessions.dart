import 'package:flutter/material.dart';

import 'ui.dart';

/// Sessions of a Super agent's direct chat, as `super_agents/sessions.rs` and
/// `desktop/ui/agents.js` split it: one chat, divided where the local day
/// changes or where a session was closed. Earlier sessions fold into cards
/// that scroll with the text; a card opens only its session.

typedef LocalTime = DateTime Function(int ms);

DateTime _deviceTime(int ms) => DateTime.fromMillisecondsSinceEpoch(ms);

const _turnGap = 30 * 60 * 1000;

bool englishSessions(BuildContext context) =>
    View.of(context).platformDispatcher.locale.languageCode == 'en';

/// Only an agent's own direct chat is split: not training, team or followed
/// project chats.
bool isDirectAgentChat(Map<String, dynamic>? chat) =>
    chat?['agent_id'] is String && chat!['id'] == '${chat['agent_id']}-direct';

bool closesSession(Map<String, dynamic>? message) =>
    (message?['activity'] as List? ?? const []).any(
      (event) =>
          event is Map &&
          event['kind'] == 'session' &&
          event['action'] == 'close',
    );

/// A full session closes by itself (`sessions::close_if_full`): its last
/// reply stays in view until the next message.
bool _closedByHand(Map<String, dynamic>? message) =>
    (message?['activity'] as List? ?? const []).any(
      (event) =>
          event is Map &&
          event['kind'] == 'session' &&
          event['action'] == 'close' &&
          event['auto'] != true,
    );

/// Messages you wrote: a grown count drops an open session.
int ownMessages(List<Map<String, dynamic>> messages) =>
    messages.where(_own).length;

bool _own(Map<String, dynamic> message) =>
    message['role'] == 'user' && (message['author'] ?? '') == '';

int? _at(Map<String, dynamic> message) => switch (message['created_at']) {
  final num at => at.toInt(),
  _ => null,
};

String _day(DateTime time) => '${time.year}-${time.month}-${time.day}';

/// Index where each session starts (`sessions::starts_in`). A closed last
/// session adds an empty current one at `messages.length`.
List<int> sessionStarts(
  List<Map<String, dynamic>> messages, {
  LocalTime local = _deviceTime,
}) {
  final starts = <int>[];
  String? day;
  var last = 0;
  var closed = false;
  for (final (index, message) in messages.indexed) {
    final at = _at(message);
    final date = at == null ? null : _day(local(at));
    final newDay =
        day != null &&
        date != null &&
        date != day &&
        (message['role'] == 'user' || at! - last >= _turnGap);
    if (index == 0 || closed || newDay) {
      starts.add(index);
      day = date;
    } else {
      day ??= date;
    }
    if (at != null) last = at;
    closed = closesSession(message);
  }
  if (closed && _closedByHand(messages.last)) starts.add(messages.length);
  return starts;
}

class SessionUsage {
  const SessionUsage({
    this.prompt = 0,
    this.completion = 0,
    this.total = 0,
    this.requests = 0,
    this.cost,
  });
  final num prompt, completion, total, requests;

  /// Estimated USD, null when no turn of the session had a price.
  final double? cost;
}

/// What a session cost: the `usage` events its turns saved. Events of the
/// turn still running (at or after [since]) are skipped.
SessionUsage? sessionUsage(
  Iterable<Map<String, dynamic>> messages, {
  int since = 0,
}) {
  num prompt = 0, completion = 0, total = 0, requests = 0;
  double? cost;
  var any = false;
  num count(Object? value) => value is num ? value : 0;
  for (final message in messages) {
    for (final event in (message['activity'] as List? ?? const [])) {
      if (event is! Map || event['kind'] != 'usage') continue;
      final at = event['at'];
      if (since != 0 && at is num && at >= since) continue;
      if (count(event['total_tokens']) == 0) continue;
      any = true;
      prompt += count(event['prompt_tokens']);
      completion += count(event['completion_tokens']);
      total += count(event['total_tokens']);
      requests += count(event['requests']);
      if (event['cost_usd'] case final num price) {
        cost = (cost ?? 0) + price;
      }
    }
  }
  return any
      ? SessionUsage(
          prompt: prompt,
          completion: completion,
          total: total,
          requests: requests,
          cost: cost,
        )
      : null;
}

/// Italian number: `,` decimals and `.` thousands from five digits, like
/// `Intl.NumberFormat('it')`.
String _number(
  num value,
  int digits, {
  bool fixed = false,
  bool english = false,
}) {
  var text = value.toStringAsFixed(digits);
  var decimals = '';
  if (text.contains('.')) {
    decimals = text.substring(text.indexOf('.') + 1);
    text = text.substring(0, text.indexOf('.'));
    if (!fixed) decimals = decimals.replaceFirst(RegExp(r'0+$'), '');
  }
  if (text.length >= (english ? 4 : 5)) {
    text = text.replaceAllMapped(
      RegExp(r'\B(?=(\d{3})+$)'),
      (_) => english ? ',' : '.',
    );
  }
  return decimals.isEmpty ? text : '$text${english ? '.' : ','}$decimals';
}

/// `1000` → `1k`, `1500` → `1,5k`, millions as `M` (desktop `formatTokens`).
String formatTokens(num value, {bool english = false}) {
  final n = value < 0 ? 0 : value;
  if (n < 1000) return _number(n, 3, english: english);
  var scaled = n / 1000, suffix = 'k';
  if ((scaled * 10).round() / 10 >= 1000) {
    scaled = n / 1e6;
    suffix = 'M';
  }
  return '${_number(scaled, scaled < 100 ? 1 : 0, english: english)}$suffix';
}

String exactTokens(num value, {bool english = false}) =>
    '${_number(value, 3, english: english)} ${english ? 'tokens' : 'token'}';

/// About two significant digits, down to $0.00001 (desktop `formatUsd`).
String formatUsd(num value, {bool english = false}) {
  final n = value < 0 ? 0 : value;
  String usd(num amount, int digits) {
    final number = _number(amount, digits, fixed: true, english: english);
    return english ? '\$$number' : '$number\u00a0\$';
  }

  if (n > 0 && n < 0.00001) return '< ${usd(0.00001, 5)}';
  var digits = 2;
  if (n > 0 && n < 1) {
    // 1 - floor(log10(n)), counted without logarithm rounding.
    var shifted = n, places = 0;
    while (shifted < 1) {
      shifted *= 10;
      places++;
    }
    digits = (1 + places).clamp(2, 5);
  }
  return usd(n, digits);
}

String usageText(SessionUsage? usage, {bool english = false}) => usage == null
    ? ''
    : usage.cost != null
    ? '${formatTokens(usage.total, english: english)} · ${formatUsd(usage.cost!, english: english)}'
    : '${formatTokens(usage.total, english: english)} ${english ? 'tokens' : 'token'}';

class AgentSession {
  const AgentSession({
    required this.start,
    required this.end,
    required this.title,
    required this.count,
    this.usage,
    this.snippet = '',
    this.english = false,
  });

  /// Messages `start..end` of the chat.
  final int start, end;
  final String title;
  final int count;
  final SessionUsage? usage;
  final bool english;

  /// Your first message, on one line.
  final String snippet;

  String get meta => [
    english
        ? (count == 1 ? '1 message' : '$count messages')
        : (count == 1 ? '1 messaggio' : '$count messaggi'),
    usageText(usage, english: english),
  ].where((part) => part.isNotEmpty).join(' · ');
}

const _months = [
  'gennaio',
  'febbraio',
  'marzo',
  'aprile',
  'maggio',
  'giugno',
  'luglio',
  'agosto',
  'settembre',
  'ottobre',
  'novembre',
  'dicembre',
];
const _englishMonths = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

String _hm(DateTime time) =>
    '${time.hour.toString().padLeft(2, '0')}:'
    '${time.minute.toString().padLeft(2, '0')}';

String _dayLabel(DateTime time, DateTime today, bool english) {
  if (_day(time) == _day(today)) return english ? 'Today' : 'Oggi';
  final day = english
      ? '${_englishMonths[time.month - 1]} ${time.day}'
      : '${time.day} ${_months[time.month - 1]}';
  return time.year == today.year
      ? day
      : '$day${english ? ',' : ''} ${time.year}';
}

/// All sessions, including the first one so its usage is always available.
/// Only earlier sessions become cards when there is more than one.
/// [since] is when the running turn started (0 when idle).
List<AgentSession> agentSessions(
  List<Map<String, dynamic>> messages, {
  int since = 0,
  LocalTime local = _deviceTime,
  int? now,
  bool english = false,
}) {
  final starts = sessionStarts(messages, local: local);
  if (starts.isEmpty) return const [];
  final today = local(now ?? DateTime.now().millisecondsSinceEpoch);
  final slices = [
    for (final (i, start) in starts.indexed)
      (
        start,
        i + 1 < starts.length ? starts[i + 1] : messages.length,
        messages.sublist(
          start,
          i + 1 < starts.length ? starts[i + 1] : messages.length,
        ),
      ),
  ];
  final firsts = [
    for (final (_, _, slice) in slices) slice.map(_at).nonNulls.firstOrNull,
  ];
  return [
    for (final (i, (start, end, slice)) in slices.indexed)
      () {
        final at = firsts[i];
        var title = at == null
            ? start >= messages.length
                  ? (english ? 'New session' : 'Nuova sessione')
                  : (english ? 'Earlier session' : 'Sessione precedente')
            : _dayLabel(local(at), today, english);
        // Several sessions on one day tell themselves apart by their hours.
        if (at != null &&
            firsts
                    .where(
                      (other) =>
                          other != null &&
                          _day(local(other)) == _day(local(at)),
                    )
                    .length >
                1) {
          final from = _hm(local(at)),
              to = _hm(local(slice.map(_at).nonNulls.last));
          title += ' · ${from == to ? from : '$from–$to'}';
        }
        final first = slice
            .where(
              (m) =>
                  _own(m) &&
                  m['content'] is String &&
                  (m['content'] as String).trim().isNotEmpty,
            )
            .firstOrNull;
        final line = (first?['content'] as String? ?? '')
            .replaceAll(RegExp(r'\s+'), ' ')
            .trim();
        return AgentSession(
          start: start,
          end: end,
          title: title,
          count: slice.length,
          english: english,
          usage: sessionUsage(slice, since: since),
          snippet: line.length > 160 ? line.substring(0, 160) : line,
        );
      }(),
  ];
}

/// The earlier session opened from its card, while it is still there.
typedef OpenSession = ({String conversation, int start, int users});

/// [open] is dropped when it belongs to another chat, its session is gone or
/// a new message of yours left it behind.
AgentSession? openedSession(
  OpenSession? open,
  List<AgentSession> sessions,
  String? conversation,
  List<Map<String, dynamic>> messages,
) {
  if (open == null ||
      open.conversation != conversation ||
      ownMessages(messages) > open.users ||
      sessions.isEmpty) {
    return null;
  }
  return sessions
      .take(sessions.length - 1)
      .where((session) => session.start == open.start)
      .firstOrNull;
}

/// An earlier session folded inline, where it starts: it scrolls with the
/// text and opens only that session.
class SessionCard extends StatelessWidget {
  const SessionCard({super.key, required this.session, required this.onOpen});
  final AgentSession session;
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    hint: session.english
        ? 'Open only this session'
        : 'Apri solo questa sessione',
    child: Material(
      color: panel,
      borderRadius: BorderRadius.circular(16),
      clipBehavior: Clip.antiAlias,
      child: RDGestureDetector(
        onTap: onOpen,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(14, 10, 10, 10),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    // One paragraph: the title stays whole, the meta yields.
                    Text.rich(
                      TextSpan(
                        text: session.title,
                        style: const TextStyle(
                          color: textColor,
                          fontSize: 14,
                          height: 1.3,
                          fontWeight: FontWeight.w600,
                        ),
                        children: [
                          TextSpan(
                            text: '   ${session.meta}',
                            style: const TextStyle(
                              color: muted,
                              fontSize: 12,
                              fontWeight: FontWeight.w400,
                              fontFeatures: [FontFeature.tabularFigures()],
                            ),
                          ),
                        ],
                      ),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    if (session.snippet.isNotEmpty) ...[
                      const SizedBox(height: 3),
                      Text(
                        session.snippet,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: muted,
                          fontSize: 13,
                          height: 1.3,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(width: 8),
              const Icon(Icons.chevron_right_rounded, color: muted, size: 22),
            ],
          ),
        ),
      ),
    ),
  );
}

/// Pinned under the header while an earlier session is open.
class SessionBar extends StatelessWidget implements PreferredSizeWidget {
  const SessionBar({super.key, required this.session, required this.onBack});
  final AgentSession session;
  final VoidCallback onBack;

  @override
  Size get preferredSize => const Size.fromHeight(60);

  @override
  Widget build(BuildContext context) => MediaQuery.withClampedTextScaling(
    maxScaleFactor: 1.3,
    child: Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
      child: Semantics(
        container: true,
        label: session.title,
        child: GlassSurface(
          borderRadius: BorderRadius.circular(24),
          child: SizedBox(
            height: 48,
            child: Row(
              children: [
                RDButton.textIcon(
                  onPressed: onBack,
                  icon: const Icon(Icons.chevron_left_rounded, size: 22),
                  label: Text(
                    session.english ? 'Back to chat' : 'Torna alla chat',
                  ),
                  style: glassButtonStyle().copyWith(
                    padding: const WidgetStatePropertyAll(
                      EdgeInsets.fromLTRB(10, 0, 14, 0),
                    ),
                  ),
                ),
                Container(
                  width: 1,
                  height: 24,
                  color: textColor.withValues(alpha: .14),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: ExcludeSemantics(
                    child: Column(
                      mainAxisAlignment: MainAxisAlignment.center,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          session.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: textColor,
                            fontSize: 14,
                            height: 1.2,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        Text(
                          session.meta,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: muted,
                            fontSize: 12,
                            height: 1.2,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
                const SizedBox(width: 16),
              ],
            ),
          ),
        ),
      ),
    ),
  );
}

/// Usage of the session on screen, next to the PC in the header.
class SessionUsageLabel extends StatelessWidget {
  const SessionUsageLabel({super.key, required this.session});
  final AgentSession session;

  @override
  Widget build(BuildContext context) {
    final usage = session.usage;
    final english = session.english;
    final text = usage == null
        ? exactTokens(0, english: english)
        : usageText(usage, english: english);
    return RDGestureDetector(
      onTap: () => showSessionUsage(context, session),
      label: [
        '${english ? 'Usage' : 'Utilizzo'} · ${session.title}: ${exactTokens(usage?.total ?? 0, english: english)}',
        if (usage?.cost case final cost?)
          '${english ? 'estimated cost' : 'costo stimato'} ${formatUsd(cost, english: english)}',
      ].join(' · '),
      excludeSemantics: true,
      borderRadius: BorderRadius.circular(8),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Icon(Icons.data_usage_rounded, size: 12, color: muted),
            const SizedBox(width: 4),
            Text(
              text,
              style: const TextStyle(
                fontSize: 12,
                height: 1.2,
                fontWeight: FontWeight.w500,
                color: muted,
                fontFeatures: [FontFeature.tabularFigures()],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

Future<void> showSessionUsage(BuildContext context, AgentSession session) {
  final usage = session.usage;
  final english = session.english;
  Widget row(String label, num tokens) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 6),
    child: Row(
      children: [
        Expanded(
          child: Text(label, style: const TextStyle(color: muted)),
        ),
        Text(
          formatTokens(tokens, english: english),
          semanticsLabel: exactTokens(tokens, english: english),
          style: const TextStyle(
            color: textColor,
            fontFeatures: [FontFeature.tabularFigures()],
          ),
        ),
      ],
    ),
  );
  return showModalBottomSheet<void>(
    context: context,
    showDragHandle: true,
    builder: (context) => SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(24, 0, 24, 20),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.baseline,
              textBaseline: TextBaseline.alphabetic,
              children: [
                Expanded(
                  child: Text(
                    '${english ? 'This session' : 'Questa sessione'} · ${session.title}',
                    style: const TextStyle(
                      color: textColor,
                      fontSize: 17,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                const SizedBox(width: 12),
                Text(
                  usage?.cost == null
                      ? '—'
                      : formatUsd(usage!.cost!, english: english),
                  style: const TextStyle(
                    color: textColor,
                    fontSize: 15,
                    fontWeight: FontWeight.w600,
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            row(english ? 'Input' : 'Ingresso', usage?.prompt ?? 0),
            row(english ? 'Output' : 'Uscita', usage?.completion ?? 0),
            if ((usage?.requests ?? 0) > 0)
              row(
                english ? 'Model requests' : 'Richieste al modello',
                usage!.requests,
              ),
            if (usage == null)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  english
                      ? 'No usage recorded for this session.'
                      : 'Nessun consumo registrato per questa sessione.',
                  style: const TextStyle(
                    color: muted,
                    fontSize: 13,
                    height: 1.4,
                  ),
                ),
              ),
          ],
        ),
      ),
    ),
  );
}

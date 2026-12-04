import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'agent_avatar.dart';
import 'history_v3.dart';
import 'ui.dart';

/// PCs from relay protocol 12 answer the `dashboard` action.
const dashboardProtocol = 12;

// Desktop --hover and --soft-border.
const _hover = Color(0xff2f2e3d), _rule = Color(0xff413f56);
const _tabular = [FontFeature.tabularFigures()];
const _months = [
  'gen', 'feb', 'mar', 'apr', 'mag', 'giu', //
  'lug', 'ago', 'set', 'ott', 'nov', 'dic',
];

// Intl `it` groups thousands only from five digits.
String _group(String digits) => digits.length < 5
    ? digits
    : digits.replaceAllMapped(RegExp(r'\B(?=(\d{3})+$)'), (_) => '.');

int _exponent(num n) =>
    int.parse(n.toDouble().toStringAsExponential().split('e').last);

String formatCount(num n) => _group(n.round().toString());

/// Desktop `formatUsd` in Italian; `null` is a cost nobody priced.
String formatUsd(num? value) {
  if (value == null) return 'Non disponibile';
  final n = math.max(0, value).toDouble();
  if (n > 0 && n < 0.00001) return '< 0,00001\u00a0\$';
  final digits = n == 0 || n >= 1
      ? 2
      : math.min(5, math.max(2, 1 - _exponent(n)));
  final parts = n.toStringAsFixed(digits).split('.');
  return '${_group(parts[0])},${parts[1]}\u00a0\$';
}

/// `2026-10-01` → `1 ott`.
String formatDay(String day) {
  final parts = day.split('-');
  return '${int.parse(parts[2])} ${_months[int.parse(parts[1]) - 1]}';
}

String _key(DateTime d) =>
    '${d.year}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';

int _int(Object? value) => (value as num?)?.toInt() ?? 0;

class DayUsage {
  const DayUsage({
    required this.day,
    required this.observed,
    required this.tokens,
    required this.requests,
    required this.unpricedTokens,
    required this.unpricedRequests,
    required this.cost,
  });
  final String day;

  /// On or after the day the PC started recording.
  final bool observed;
  final int tokens, requests, unpricedTokens, unpricedRequests;

  /// `null` when no request of the day has a known price.
  final double? cost;
}

/// The desktop `bins`: one entry per local day up to the PC's `today`.
List<DayUsage> dashboardBins(
  Map<String, dynamic> usage,
  int days, {
  String project = '',
  String agent = '',
}) {
  final today = DateTime.parse(usage['today'] as String);
  final started = usage['started_on'] as String?;
  final rows = (usage['rows'] as List).whereType<Map>().toList();
  return [
    for (var back = days - 1; back >= 0; back--)
      () {
        final day = _key(DateTime(today.year, today.month, today.day - back));
        final observed = started != null && day.compareTo(started) >= 0;
        final picked = rows.where(
          (r) =>
              r['day'] == day &&
              (project.isEmpty || r['project_id'] == project) &&
              (agent.isEmpty || r['agent_id'] == agent),
        );
        int sum(String field) => picked.fold(0, (n, r) => n + _int(r[field]));
        final known = [
          for (final r in picked)
            if (r['cost_usd'] is num) (r['cost_usd'] as num).toDouble(),
        ];
        return DayUsage(
          day: day,
          observed: observed,
          tokens: sum('tokens'),
          requests: sum('requests'),
          unpricedTokens: sum('unpriced_tokens'),
          unpricedRequests: sum('unpriced_requests'),
          cost: known.isNotEmpty
              ? known.fold<double>(0, (n, c) => n + c)
              : picked.isNotEmpty || !observed
              ? null
              : 0,
        );
      }(),
  ];
}

List<Map<String, dynamic>> _members(Map<String, dynamic> task) => [
  task,
  for (final child in task['children'] as List? ?? const [])
    if (child is Map) Map<String, dynamic>.from(child),
];

bool _matches(Map<String, dynamic> row, String project, String agent) =>
    (project.isEmpty || (row['project_id'] ?? '') == project) &&
    (agent.isEmpty || (row['agent_id'] ?? '') == agent);

List<Map<String, dynamic>> dashboardChats(
  ChatIndex index,
  List running, {
  String project = '',
  String agent = '',
}) => [
  for (final chat in index.chats)
    if (running.contains(chat['id']) && _matches(chat, project, agent)) chat,
];

List<Map<String, dynamic>> dashboardTasks(
  List<Map<String, dynamic>> tasks, {
  String project = '',
  String agent = '',
}) => [
  for (final task in tasks)
    if (task['stage'] == 'active' &&
        _members(task).any((m) => _matches(m, project, agent)))
      task,
];

/// Live agents in their sidebar order.
List<Map<String, dynamic>> dashboardRoster(ChatIndex index) =>
    index.agents.values.where((a) => a['state'] != 'deleted').toList()
      ..sort((a, b) {
        final order = _int(a['position']).compareTo(_int(b['position']));
        return order != 0
            ? order
            : '${a['name'] ?? ''}'.compareTo('${b['name'] ?? ''}');
      });

List<Map<String, dynamic>> dashboardAgents(
  ChatIndex index,
  List<Map<String, dynamic>> tasks, {
  String project = '',
  String agent = '',
}) => [
  for (final a in dashboardRoster(index))
    if (a['state'] == 'active' &&
        const {
          'working',
          'typing',
          'waiting',
        }.contains((a['activity'] as Map?)?['kind']) &&
        (agent.isEmpty || a['id'] == agent) &&
        (project.isEmpty ||
            index.chats.any(
              (c) =>
                  c['id'] == (a['activity'] as Map)['conversation_id'] &&
                  c['project_id'] == project,
            ) ||
            tasks.any(
              (t) =>
                  t['project_id'] == project &&
                  _members(t).any(
                    (m) => m['agent_id'] == a['id'] && m['stage'] == 'active',
                  ),
            )))
      a,
];

/// Filter choices: the PC's live entries, then the ones only the ledger
/// still names.
({Map<String, String> projects, Map<String, String> agents}) dashboardFilters(
  ChatIndex index,
  List rows,
) {
  final projects = {
    for (final p in index.projects.entries) p.key: '${p.value['name'] ?? ''}',
  };
  final agents = {
    for (final a in dashboardRoster(index))
      a['id'] as String: '${a['name'] ?? ''}',
  };
  for (final row in rows.whereType<Map>()) {
    final project = row['project_id'], agent = row['agent_id'];
    if (project is String && project.isNotEmpty) {
      projects.putIfAbsent(project, () => 'Progetto eliminato');
    }
    if (agent is String && agent.isNotEmpty) {
      agents.putIfAbsent(agent, () => 'Agente eliminato');
    }
  }
  return (projects: projects, agents: agents);
}

/// The chat a task row opens: its own, else the first active member's.
String? dashboardTaskChat(Map<String, dynamic> task) => _members(task)
    .where((m) => m == task || m['stage'] == 'active')
    .map((m) => m['conversation_id'])
    .whereType<String>()
    .firstOrNull;

/// Dashboard of the selected PC. Pops with the id of the chat to open.
class DashboardPage extends StatefulWidget {
  const DashboardPage({
    super.key,
    required this.pcName,
    required this.index,
    required this.request,
  });
  final String pcName;

  /// Read on every build: projects, chats and agents come from Firestore.
  final ChatIndex Function() index;
  final Future<Map<String, dynamic>> Function() request;

  @override
  State<DashboardPage> createState() => _DashboardPageState();
}

class _DashboardPageState extends State<DashboardPage> {
  Map<String, dynamic>? usage;
  List<Map<String, dynamic>> tasks = [];
  DateTime? at;
  bool failed = false;
  Future<void>? pending;
  Timer? timer;
  int days = 7;
  String project = '', agent = '';
  String? expanded;

  @override
  void initState() {
    super.initState();
    refresh();
  }

  @override
  void dispose() {
    timer?.cancel();
    super.dispose();
  }

  Future<void> refresh() => pending ??= load().whenComplete(() {
    pending = null;
    if (mounted) setState(schedule);
  });

  Future<void> load() async {
    timer?.cancel();
    setState(() {});
    try {
      final data = await widget.request();
      final next = data['usage'], list = data['tasks'];
      if (next is! Map ||
          next['today'] is! String ||
          next['rows'] is! List ||
          next['running_chats'] is! List ||
          list is! List) {
        throw const FormatException('invalid_dashboard_response');
      }
      if (!mounted) return;
      setState(() {
        usage = Map<String, dynamic>.from(next);
        tasks = [
          for (final task in list)
            if (task is Map) Map<String, dynamic>.from(task),
        ];
        at = DateTime.now();
        failed = false;
      });
    } catch (_) {
      if (mounted) setState(() => failed = true);
    }
  }

  void schedule() {
    timer?.cancel();
    timer = Timer(const Duration(seconds: 30), () {
      if (WidgetsBinding.instance.lifecycleState == AppLifecycleState.resumed) {
        refresh();
      } else {
        schedule();
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final loading = pending != null, data = usage;
    final status = failed
        ? 'Impossibile aggiornare la dashboard. Tocca Aggiorna per riprovare.'
        : loading
        ? 'Aggiornamento dashboard...'
        : at == null
        ? ''
        : 'Aggiornato alle ${at!.hour.toString().padLeft(2, '0')}:${at!.minute.toString().padLeft(2, '0')}';
    return Scaffold(
      appBar: AppBar(
        leading: RDButton.icon(
          tooltip: 'Indietro',
          icon: const Icon(Icons.arrow_back_rounded),
          onPressed: () => Navigator.maybePop(context),
        ),
        title: const Text('Dashboard'),
        actions: [
          RDButton.icon(
            onPressed: loading ? null : refresh,
            tooltip: 'Aggiorna',
            icon: const Icon(Icons.refresh_rounded),
          ),
        ],
      ),
      body: SafeArea(
        child: RefreshIndicator(
          onRefresh: refresh,
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 760),
              child: ListView(
                physics: const AlwaysScrollableScrollPhysics(),
                padding: const EdgeInsets.fromLTRB(24, 8, 24, 32),
                children: [
                  Semantics(
                    liveRegion: true,
                    child: Text(
                      status,
                      style: TextStyle(
                        color: failed
                            ? Theme.of(context).colorScheme.error
                            : muted,
                        fontSize: 13,
                      ),
                    ),
                  ),
                  if (data == null && loading)
                    const Padding(
                      padding: EdgeInsets.only(top: 16),
                      child: LinearProgressIndicator(),
                    ),
                  if (data != null) ...content(data),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  List<Widget> content(Map<String, dynamic> data) {
    final index = widget.index();
    final options = dashboardFilters(index, data['rows'] as List);
    // A choice that disappeared from the PC falls back to "all".
    final project = options.projects.containsKey(this.project)
        ? this.project
        : '';
    final agent = options.agents.containsKey(this.agent) ? this.agent : '';
    final agents = index.agents;
    String projectName(Object? id) =>
        index.projects[id]?['name']?.toString() ?? 'Senza progetto';
    String agentName(Map<String, dynamic> task) =>
        _members(task)
            .map((m) => agents[m['agent_id']]?['name'])
            .whereType<String>()
            .firstOrNull ??
        'Agente eliminato';
    final values = dashboardBins(data, days, project: project, agent: agent);
    final started = data['started_on'] as String?;
    void open(String? chat) {
      if (chat != null) Navigator.pop(context, chat);
    }

    return [
      const SizedBox(height: 16),
      filters(options, project, agent),
      const SizedBox(height: 32),
      section('tasks', 'Attività in corso', 'Nessuna attività in corso.', [
        for (final task in dashboardTasks(
          tasks,
          project: project,
          agent: agent,
        ))
          _DashboardRow(
            title: '${task['title'] ?? ''}',
            subtitle: '${agentName(task)} · ${projectName(task['project_id'])}',
            onTap: dashboardTaskChat(task) == null
                ? null
                : () => open(dashboardTaskChat(task)),
          ),
      ]),
      const SizedBox(height: 32),
      section(
        'agents',
        'Super agents attivi',
        'Nessun agente al lavoro o in attesa.',
        [
          for (final a in dashboardAgents(
            index,
            tasks,
            project: project,
            agent: agent,
          ))
            _DashboardRow(
              leading: AgentAvatar(AgentLook.of(a), size: 36),
              title: '${a['name'] ?? ''}',
              subtitle: (a['role'] as String?)?.trim().isNotEmpty == true
                  ? a['role'] as String
                  : 'Al lavoro',
              onTap: () => open('${a['id']}-direct'),
            ),
        ],
      ),
      const SizedBox(height: 32),
      section(
        'chats',
        'Chat attive',
        'Nessuna chat sta generando una risposta.',
        [
          for (final chat in dashboardChats(
            index,
            data['running_chats'] as List,
            project: project,
            agent: agent,
          ))
            _DashboardRow(
              title: (chat['title'] as String?)?.trim().isNotEmpty == true
                  ? chat['title'] as String
                  : 'Nuova chat',
              subtitle: projectName(chat['project_id']),
              onTap: () => open(chat['id'] as String),
            ),
        ],
      ),
      const SizedBox(height: 40),
      Text('Consumi giornalieri', style: _heading),
      const SizedBox(height: 6),
      Text(
        'Registrati sul PC ${widget.pcName} dal ${started == null ? 'Non disponibile' : formatDay(started)}. Giorni locali, conservati per 90 giorni. I totali precedenti non vengono retrodatati.',
        style: const TextStyle(color: muted, fontSize: 13, height: 1.4),
      ),
      const SizedBox(height: 16),
      UsageChart(cost: false, values: values),
      const SizedBox(height: 12),
      UsageChart(cost: true, values: values),
      const SizedBox(height: 8),
      RDDisclosure(
        key: const PageStorageKey('dashboard-daily'),
        title: const Text('Dati giornalieri'),
        tilePadding: EdgeInsets.zero,
        children: [_DailyTable(values: values)],
      ),
    ];
  }

  Widget filters(
    ({Map<String, String> projects, Map<String, String> agents}) options,
    String project,
    String agent,
  ) {
    final period = RDSelect<int>(
      value: days,
      label: 'Periodo',
      entries: [
        for (final n in const [7, 30, 90])
          GlassMenuEntry(value: n, label: '$n giorni'),
      ],
      onChanged: (n) => setState(() => days = n),
    );
    final projects = RDSelect<String>(
      value: project,
      label: 'Progetto',
      entries: [
        const GlassMenuEntry(value: '', label: 'Tutti i progetti'),
        for (final p in options.projects.entries)
          GlassMenuEntry(value: p.key, label: p.value),
      ],
      onChanged: (id) => setState(() => this.project = id),
    );
    final agents = RDSelect<String>(
      value: agent,
      label: 'Super agent',
      entries: [
        const GlassMenuEntry(value: '', label: 'Tutti gli agenti e le chat'),
        for (final a in options.agents.entries)
          GlassMenuEntry(value: a.key, label: a.value),
      ],
      onChanged: (id) => setState(() => this.agent = id),
    );
    return LayoutBuilder(
      builder: (context, box) => box.maxWidth >= 600
          ? Row(
              children: [
                Expanded(flex: 2, child: period),
                const SizedBox(width: 12),
                Expanded(flex: 3, child: projects),
                const SizedBox(width: 12),
                Expanded(flex: 3, child: agents),
              ],
            )
          : Column(
              children: [
                Row(
                  children: [
                    Expanded(flex: 2, child: period),
                    const SizedBox(width: 12),
                    Expanded(flex: 3, child: projects),
                  ],
                ),
                const SizedBox(height: 12),
                agents,
              ],
            ),
    );
  }

  Widget section(String kind, String title, String empty, List<Widget> rows) {
    final open = expanded == kind;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Semantics(
                header: true,
                child: Text(title, style: _heading),
              ),
            ),
            Text(
              formatCount(rows.length),
              style: const TextStyle(
                color: muted,
                fontSize: 22,
                fontWeight: FontWeight.w500,
                fontFeatures: _tabular,
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        if (rows.isEmpty)
          Text(empty, style: const TextStyle(color: muted, fontSize: 14)),
        for (final row in rows.take(open ? rows.length : 3))
          Padding(padding: const EdgeInsets.only(bottom: 8), child: row),
        if (rows.length > 3)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: RDButton.outlined(
              onPressed: () => setState(() => expanded = open ? null : kind),
              child: Text(
                open ? 'Mostra meno' : 'Mostra tutti (${rows.length})',
              ),
            ),
          ),
      ],
    );
  }
}

const _heading = TextStyle(
  color: textColor,
  fontSize: 16,
  fontWeight: FontWeight.w600,
);

class _DashboardRow extends StatelessWidget {
  const _DashboardRow({
    required this.title,
    required this.subtitle,
    required this.onTap,
    this.leading,
  });
  final String title, subtitle;
  final Widget? leading;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Material(
    color: panel,
    borderRadius: BorderRadius.circular(12),
    clipBehavior: Clip.antiAlias,
    child: RDGestureDetector(
      onTap: onTap,
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 60),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(14, 12, 12, 12),
          child: Row(
            children: [
              if (leading != null) ...[leading!, const SizedBox(width: 12)],
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: textColor,
                        fontSize: 14,
                        height: 1.3,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: muted, fontSize: 12),
                    ),
                  ],
                ),
              ),
              if (onTap != null) ...[
                const SizedBox(width: 8),
                const Icon(Icons.chevron_right_rounded, color: muted, size: 22),
              ],
            ],
          ),
        ),
      ),
    ),
  );
}

/// Daily bars: tap or slide across them to read a day.
class UsageChart extends StatefulWidget {
  const UsageChart({super.key, required this.cost, required this.values});
  final bool cost;
  final List<DayUsage> values;

  @override
  State<UsageChart> createState() => _UsageChartState();
}

class _UsageChartState extends State<UsageChart> {
  int? selected;

  @override
  void didUpdateWidget(UsageChart old) {
    super.didUpdateWidget(old);
    if (old.values.length != widget.values.length) selected = null;
  }

  num? amount(DayUsage b) => !b.observed
      ? null
      : widget.cost
      ? b.cost
      : b.tokens;

  String format(num? value) =>
      widget.cost ? formatUsd(value) : formatCount(value ?? 0);

  String label(DayUsage b) =>
      '${formatDay(b.day)}: ${b.observed ? format(amount(b)) : 'Non registrato'}'
      '${widget.cost && b.unpricedRequests > 0 ? ' · ${formatCount(b.unpricedTokens)} token senza prezzo' : ''}';

  void pick(double x, double width) {
    final count = widget.values.length;
    final next = (x / width * count).floor().clamp(0, count - 1);
    if (next == selected) return;
    HapticFeedback.selectionClick();
    setState(() => selected = next);
  }

  @override
  Widget build(BuildContext context) {
    final values = widget.values, cost = widget.cost;
    final title = cost ? 'Costo (USD)' : 'Token';
    final sum = values.fold<num>(0, (n, b) => n + (amount(b) ?? 0));
    final unknown =
        cost &&
        values.any((b) => b.requests > 0) &&
        !values.any((b) => b.requests > 0 && b.cost != null);
    final max = values.fold<num>(0, (n, b) => math.max(n, amount(b) ?? 0));
    final step = max > 0
        ? math.max(cost ? 0 : 1, math.pow(10, _exponent(max)) / 2)
        : 1;
    var top = max > 0 ? ((max / step).floor() + 1) * step : 0;
    if (!cost) top = (top / 2).ceil() * 2;
    final last = values.length - 1, middle = last ~/ 2;
    final current = selected == null ? null : values[selected!];
    final dense = values.length > 30;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: panel,
        borderRadius: BorderRadius.circular(16),
      ),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.baseline,
              textBaseline: TextBaseline.alphabetic,
              children: [
                Expanded(
                  child: Semantics(
                    header: true,
                    child: Text(
                      title,
                      style: const TextStyle(
                        color: textColor,
                        fontSize: 14,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ),
                Text(
                  unknown ? 'Non disponibile' : format(sum),
                  style: const TextStyle(
                    color: textColor,
                    fontSize: 22,
                    fontWeight: FontWeight.w500,
                    fontFeatures: _tabular,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 4),
            Text(
              !cost
                  ? 'Ingresso e uscita, incluse chat normali e lavoro degli agenti.'
                  : values.any((b) => b.unpricedRequests > 0)
                  ? 'Stima parziale. Le richieste senza prezzo noto sono escluse.'
                  : 'Stima ai prezzi in vigore alla richiesta.',
              style: const TextStyle(color: muted, fontSize: 12, height: 1.4),
            ),
            const SizedBox(height: 16),
            SizedBox(
              height: 150,
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  ExcludeSemantics(
                    child: SizedBox(
                      width: 52,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.end,
                        mainAxisAlignment: MainAxisAlignment.spaceBetween,
                        children: [
                          for (final part in const [1, .5, 0])
                            Text(
                              top > 0
                                  ? format(top * part)
                                  : part == 0
                                  ? format(0)
                                  : '',
                              maxLines: 1,
                              style: const TextStyle(
                                color: muted,
                                fontSize: 11,
                                fontFeatures: _tabular,
                              ),
                            ),
                        ],
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: LayoutBuilder(
                      builder: (context, box) => Semantics(
                        label: title,
                        slider: true,
                        value: current == null
                            ? 'Nessun giorno selezionato'
                            : label(current),
                        increasedValue: label(
                          values[math.min(last, (selected ?? last) + 1)],
                        ),
                        decreasedValue: label(
                          values[math.max(0, (selected ?? last) - 1)],
                        ),
                        onIncrease: () => setState(
                          () =>
                              selected = math.min(last, (selected ?? last) + 1),
                        ),
                        onDecrease: () => setState(
                          () => selected = math.max(0, (selected ?? last) - 1),
                        ),
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTapDown: (e) =>
                              pick(e.localPosition.dx, box.maxWidth),
                          onHorizontalDragStart: (e) =>
                              pick(e.localPosition.dx, box.maxWidth),
                          onHorizontalDragUpdate: (e) =>
                              pick(e.localPosition.dx, box.maxWidth),
                          child: DecoratedBox(
                            decoration: const BoxDecoration(
                              border: Border(bottom: BorderSide(color: _rule)),
                            ),
                            child: Row(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                for (var i = 0; i < values.length; i++)
                                  Expanded(
                                    child: _Bar(
                                      share:
                                          amount(values[i]) == null || top == 0
                                          ? 0
                                          : amount(values[i])! / top,
                                      missing: amount(values[i]) == null,
                                      selected: i == selected,
                                      gap: dense ? .5 : 2,
                                    ),
                                  ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 6),
            ExcludeSemantics(
              child: Padding(
                padding: const EdgeInsets.only(left: 60),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    for (final i in {0, middle, last})
                      Text(
                        formatDay(values[i].day),
                        style: const TextStyle(color: muted, fontSize: 11),
                      ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 10),
            ExcludeSemantics(
              child: Text(
                current == null
                    ? 'Tocca o scorri sul grafico per i dettagli.'
                    : label(current),
                style: const TextStyle(
                  color: muted,
                  fontSize: 12,
                  fontFeatures: _tabular,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _Bar extends StatelessWidget {
  const _Bar({
    required this.share,
    required this.missing,
    required this.selected,
    required this.gap,
  });
  final double share, gap;
  final bool missing, selected;

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.symmetric(horizontal: gap),
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: selected ? _hover : null,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(4)),
      ),
      child: Align(
        alignment: Alignment.bottomCenter,
        child: missing
            ? const Padding(
                padding: EdgeInsets.only(bottom: 2),
                child: SizedBox.square(
                  dimension: 2,
                  child: ColoredBox(color: muted),
                ),
              )
            : FractionallySizedBox(
                heightFactor: share,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 28),
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: orchid.withValues(alpha: .72),
                      borderRadius: const BorderRadius.vertical(
                        top: Radius.circular(3),
                      ),
                    ),
                    child: const SizedBox.expand(),
                  ),
                ),
              ),
      ),
    ),
  );
}

class _DailyTable extends StatelessWidget {
  const _DailyTable({required this.values});
  final List<DayUsage> values;

  @override
  Widget build(BuildContext context) {
    Widget cell(String text, {bool head = false, bool start = false}) =>
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 4),
          child: Text(
            text,
            textAlign: start ? TextAlign.start : TextAlign.end,
            style: TextStyle(
              color: head ? muted : textColor,
              fontSize: head ? 12 : 13,
              fontWeight: head ? FontWeight.w600 : FontWeight.w400,
              fontFeatures: _tabular,
            ),
          ),
        );
    const missing = 'Non registrato';
    return Table(
      columnWidths: const {
        0: FlexColumnWidth(2),
        1: FlexColumnWidth(3),
        2: FlexColumnWidth(3),
        3: FlexColumnWidth(3),
      },
      defaultVerticalAlignment: TableCellVerticalAlignment.middle,
      border: const TableBorder(
        horizontalInside: BorderSide(color: _rule, width: .5),
      ),
      children: [
        TableRow(
          children: [
            cell('Data', head: true, start: true),
            cell('Token', head: true),
            cell('Costo (USD)', head: true),
            cell('Token senza prezzo', head: true),
          ],
        ),
        for (final b in values)
          TableRow(
            children: [
              cell(formatDay(b.day), start: true),
              cell(b.observed ? formatCount(b.tokens) : missing),
              cell(b.observed ? formatUsd(b.cost) : missing),
              cell(b.observed ? formatCount(b.unpricedTokens) : missing),
            ],
          ),
      ],
    );
  }
}

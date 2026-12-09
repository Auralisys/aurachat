/// History v3 as the phone reads it: chat index from `projects` +
/// `conversations` (+ `agents`) and the reader rules of contracts §1.
/// Pure functions over Firestore maps, so every rule is unit tested.
library;

import 'dart:convert';

/// Desktops from relay protocol 11 publish the v3 history and accept
/// `agent_id` in `watch`. The phone ignores older PCs (contracts §4.7).
const relayProtocol = 11;

const outdatedPcMessage =
    'Aggiorna AuraChat sul PC: questa versione non è più compatibile con il telefono.';

int deviceProtocol(Map<String, dynamic> device) =>
    switch (device['protocol']) {
      final num protocol => protocol.toInt(),
      _ => 0,
    };

bool deviceSupported(Map<String, dynamic> device) =>
    deviceProtocol(device) >= relayProtocol;

/// Rule 1: a chat whose first push has not finished has no `message_count`;
/// one not written by a v3 writer has no `synced_at`.
bool metadataReady(Map<String, dynamic>? meta) =>
    meta != null && meta['message_count'] is num && meta['synced_at'] != null;

int messageCount(Map<String, dynamic> meta) =>
    (meta['message_count'] as num?)?.toInt() ?? 0;

int metadataEpoch(Map<String, dynamic> meta) =>
    (meta['epoch'] as num?)?.toInt() ?? 0;

/// Rule 2: a `writing` lock below `message_count` means the history is being
/// rewritten; appends past the count do not matter.
bool historyRewriting(Map<String, dynamic> meta) {
  final lock = meta['writing'];
  if (lock is! Map) return false;
  return ((lock['from'] as num?)?.toInt() ?? 0) < messageCount(meta);
}

bool deleted(Map<String, dynamic> doc) => doc['deleted_at'] != null;

/// Rule 4 stand-in. FlutterFire snapshots do not expose `updateTime`; every
/// metadata write sets `synced_at` to the request time, so the stamp changes
/// whenever the document does.
String metadataVersion(Map<String, dynamic>? meta) => meta == null
    ? ''
    : [
        meta['synced_at'],
        meta['epoch'],
        meta['message_count'],
        meta['rewritten_from'],
        meta['updated_at'],
        meta['writing'],
        meta['deleted_at'],
      ].join('|');

class ChatIndex {
  const ChatIndex({
    this.projects = const {},
    this.chats = const [],
    this.agents = const {},
  });

  /// Live projects in their sidebar order: `{id: {name, order, ...}}`.
  final Map<String, Map<String, dynamic>> projects;

  /// Readable chats, most recent first, with `id`, `project_id` (null when
  /// the project is gone) and `project_name`.
  final List<Map<String, dynamic>> chats;

  /// Live Super agents: `{id: {name, avatar_text, avatar_color, ...}}`.
  final Map<String, Map<String, dynamic>> agents;
}

int _number(Object? value) => (value as num?)?.toInt() ?? 0;

ChatIndex buildIndex({
  required Map<String, Map<String, dynamic>> projects,
  required Map<String, Map<String, dynamic>> conversations,
  Map<String, Map<String, dynamic>> agents = const {},
}) {
  final liveProjects =
      projects.entries
          .where((p) => !deleted(p.value) && p.value['synced_at'] != null)
          .toList()
        ..sort((a, b) {
          final order = _number(a.value['order']).compareTo(
            _number(b.value['order']),
          );
          if (order != 0) return order;
          final created = _number(a.value['created_at']).compareTo(
            _number(b.value['created_at']),
          );
          return created != 0 ? created : a.key.compareTo(b.key);
        });
  final projectMap = {
    for (final p in liveProjects) p.key: {...p.value, 'id': p.key},
  };
  final chats = [
    for (final entry in conversations.entries)
      if (!deleted(entry.value) && metadataReady(entry.value))
        <String, dynamic>{
          ...entry.value,
          'id': entry.key,
          'project_id': projectMap.containsKey(entry.value['project_id'])
              ? entry.value['project_id']
              : null,
          'project_name':
              projectMap[entry.value['project_id']]?['name'] as String?,
        },
  ]..sort((a, b) => _number(b['updated_at']).compareTo(_number(a['updated_at'])));
  final agentMap = {
    for (final entry in agents.entries)
      if (!deleted(entry.value)) entry.key: {...entry.value, 'id': entry.key},
  };
  return ChatIndex(projects: projectMap, chats: chats, agents: agentMap);
}

/// Agent chats and the team chat open from the agents section, not from
/// projects or recents (contracts §4.6).
bool agentChat(Map<String, dynamic> chat) =>
    chat['type'] == 'team_management' ||
    chat['type'] == 'training' ||
    chat['agent_id'] is String &&
        (chat['origin'] == 'agent' ||
            chat['project_id'] == null ||
            chat['id'] == '${chat['agent_id']}-direct' ||
            (chat['type'] ?? 'chat') != 'chat');

/// What the phone may show of a chat: its messages, or keep what it has.
sealed class ReadPlan {
  const ReadPlan();
}

/// Keep the cached version and retry on the next snapshot.
class WaitRead extends ReadPlan {
  const WaitRead(this.reason);

  /// `missing` (no document yet), `not_ready`, `deleted`, `rewriting`,
  /// `incomplete` or `newer_epoch`.
  final String reason;
}

/// Messages `0..message_count` as positions in the snapshot given to
/// [planRead], still to be confirmed by re-reading the metadata version.
class ReadHistory extends ReadPlan {
  const ReadHistory(this.positions, this.version);
  final List<int> positions;
  final String version;
}

/// Rules 1–3 on one metadata snapshot and the message documents seen with
/// it, as `sync.rs::read_history` applies them on the desktop. A full read
/// of each version also honours `rewritten_from`: nothing older is kept.
ReadPlan planRead(
  Map<String, dynamic>? meta,
  List<Map<String, dynamic>> messages,
) {
  if (meta == null) return const WaitRead('missing');
  if (deleted(meta)) return const WaitRead('deleted');
  if (!metadataReady(meta)) return const WaitRead('not_ready');
  if (historyRewriting(meta)) return const WaitRead('rewriting');
  final count = messageCount(meta), epoch = metadataEpoch(meta);
  final found = <int, int>{};
  for (final (position, doc) in messages.indexed) {
    final sequence = doc['sequence'];
    if (sequence is! num || sequence < 0 || sequence >= count) continue;
    // Rule 3: a newer epoch belongs to a rewrite that has not finished.
    if (_number(doc['epoch']) > epoch) return const WaitRead('newer_epoch');
    found[sequence.toInt()] = position;
  }
  if (found.length != count) return const WaitRead('incomplete');
  return ReadHistory([
    for (var i = 0; i < count; i++) found[i]!,
  ], metadataVersion(meta));
}

/// One readable state of an open chat for the UI.
class HistoryUpdate {
  const HistoryUpdate.read(List<Map<String, dynamic>> this.messages, {
    required this.confirmed,
  }) : waiting = null;
  const HistoryUpdate.wait(String this.waiting)
    : messages = null,
      confirmed = false;

  /// The complete version, or null to keep what is shown.
  final List<Map<String, dynamic>>? messages;

  /// The server metadata still had this version after the messages were read.
  final bool confirmed;
  final String? waiting;
}

/// Applies the reader rules to the two listeners of an open chat (metadata
/// and messages): decodes only complete versions and emits them only when
/// the metadata re-read afterwards still has the same version (rule 4).
/// Firestore stays outside: [decode] reassembles chunked messages and
/// [reread] fetches the metadata again (null when it cannot).
class HistoryReader<D> {
  HistoryReader({
    required this.data,
    required this.decode,
    required this.reread,
    required this.emit,
    this.fail,
  });

  final Map<String, dynamic> Function(D doc) data;
  final Future<List<Map<String, dynamic>>> Function(List<D> docs) decode;
  final Future<({Map<String, dynamic>? meta, bool fromServer})?> Function()
  reread;
  final void Function(HistoryUpdate update) emit;
  final void Function(Object error)? fail;

  Map<String, dynamic>? _meta;
  List<D>? _docs;
  var _metaSeen = false, _metaFromCache = true, _docsFromCache = true;
  var _running = false, _again = false, _closed = false;

  void metadata(Map<String, dynamic>? meta, {bool fromCache = false}) {
    _meta = meta;
    _metaSeen = true;
    _metaFromCache = fromCache;
    _attempt();
  }

  void messages(List<D> docs, {bool fromCache = false}) {
    _docs = docs;
    _docsFromCache = fromCache;
    _attempt();
  }

  void close() => _closed = true;

  /// Retries with the snapshots already received, e.g. after a decode
  /// found chunk parts still missing.
  void retry() => _attempt();

  Future<void> _attempt() async {
    if (_closed || !_metaSeen || _docs == null) return;
    if (_running) {
      _again = true;
      return;
    }
    _running = true;
    try {
      do {
        _again = false;
        final docs = _docs!, meta = _meta;
        final fromCache = _metaFromCache || _docsFromCache;
        final plan = planRead(meta, [for (final doc in docs) data(doc)]);
        if (plan is WaitRead) {
          emit(HistoryUpdate.wait(plan.reason));
          continue;
        }
        final read = plan as ReadHistory;
        List<Map<String, dynamic>> decoded;
        try {
          decoded = await decode([for (final i in read.positions) docs[i]]);
        } on StateError {
          // Chunk parts are not listened to: the caller retries later.
          if (!_closed) emit(const HistoryUpdate.wait('parts'));
          continue;
        }
        final fresh = await reread();
        if (_closed) return;
        if (fresh == null) {
          // Offline: the listener's snapshot is the latest version known.
          if (!_again && metadataVersion(_meta) == read.version) {
            emit(HistoryUpdate.read(decoded, confirmed: false));
          }
          continue;
        }
        if (metadataVersion(fresh.meta) != read.version) {
          // Rule 4: the listener delivers the newer version; read that one.
          if (!_again) emit(const HistoryUpdate.wait('changed'));
          continue;
        }
        emit(
          HistoryUpdate.read(
            decoded,
            confirmed: fresh.fromServer && !fromCache,
          ),
        );
      } while (_again && !_closed);
    } catch (error) {
      if (!_closed) fail?.call(error);
    } finally {
      _running = false;
    }
  }
}

/// What a chunked message reassembled to, kept between the snapshots of one
/// open chat. The key is the message's sequence and epoch, so a rewritten
/// message is never served from an older version.
typedef ChunkCache = Map<String, Map<String, dynamic>>;

String _chunkKey(Map<String, dynamic> header) =>
    '${_number(header['sequence'])}/${_number(header['epoch'])}';

/// One chat's messages from their documents, reassembling the chunked ones.
///
/// Firestore sends a new snapshot for every message that arrives, and the
/// reader decodes the whole version each time: without [cache] the parts of
/// every large message were read from the network and parsed again on every
/// snapshot — in Rodrigo's chat, 25 reassemblies of 70 MB per update. The
/// cache holds what each chunked message decoded to and keeps only what the
/// version on screen still has.
///
/// [fetchParts] receives every header still to be read — index to `part_count`
/// — and returns their parts together: one message at a time was one network
/// round trip per message, in a row.
///
/// [parse] turns the joined parts into a message; `Companion` runs it off the
/// interface isolate. Throws [StateError] exactly where the serial version did,
/// so the reader keeps waiting for parts that have not arrived.
Future<List<Map<String, dynamic>>> assembleMessages(
  List<Map<String, dynamic>> headers, {
  required Future<Map<int, List<String?>>> Function(Map<int, int> wanted)
  fetchParts,
  ChunkCache? cache,
  Future<Map<String, dynamic>> Function(String source)? parse,
}) async {
  final wanted = <int, int>{};
  final keys = <int, String>{};
  for (final (index, header) in headers.indexed) {
    if (header['chunked'] != true) continue;
    final count = header['part_count'];
    if (count is! int || count < 1) throw StateError('invalid_message_parts');
    final key = _chunkKey(header);
    keys[index] = key;
    if (cache?[key] == null) wanted[index] = count;
  }
  final fetched = wanted.isEmpty ? const <int, List<String?>>{} : await fetchParts(wanted);
  final assembled = <int, Map<String, dynamic>>{};
  for (final index in wanted.keys) {
    final parts = fetched[index];
    if (parts == null || parts.length < wanted[index]!) {
      throw StateError('incomplete_message');
    }
    final chunks = parts.take(wanted[index]!).toList();
    if (chunks.any((chunk) => chunk == null)) {
      throw StateError('incomplete_message');
    }
    final message = await (parse ?? _parseMessage)(chunks.join());
    if (_number(message['sequence']) != _number(headers[index]['sequence'])) {
      throw StateError('invalid_message_sequence');
    }
    assembled[index] = message;
  }
  if (cache != null) {
    for (final entry in assembled.entries) {
      cache[keys[entry.key]!] = entry.value;
    }
    final live = keys.values.toSet();
    cache.removeWhere((key, _) => !live.contains(key));
  }
  return [
    for (final (index, header) in headers.indexed)
      if (keys.containsKey(index))
        assembled[index] ?? cache![keys[index]!]!
      else
        header,
  ];
}

Future<Map<String, dynamic>> _parseMessage(String source) async =>
    Map<String, dynamic>.from(jsonDecode(source) as Map);

/// The open chat's agent for the `watch` signal: its own `agent_id`.
String? watchedAgent(Map<String, dynamic>? chat) {
  final agent = chat?['agent_id'];
  return agent is String && agent.isNotEmpty ? agent : null;
}

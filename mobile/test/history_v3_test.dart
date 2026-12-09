import 'dart:async';

import 'package:aurachat_mobile/history_v3.dart';
import 'package:flutter_test/flutter_test.dart';

typedef Json = Map<String, dynamic>;

Json meta({
  int count = 2,
  int epoch = 1,
  Object? synced = 10,
  Json? writing,
  Object? deletedAt,
  int updated = 5,
}) => {
  'message_count': count,
  'epoch': epoch,
  'synced_at': ?synced,
  'writing': ?writing,
  'deleted_at': ?deletedAt,
  'updated_at': updated,
};

Json message(int sequence, {int epoch = 1, String? text}) => {
  'sequence': sequence,
  'epoch': epoch,
  'role': sequence.isEven ? 'user' : 'assistant',
  'content': text ?? 'm$sequence',
};

void main() {
  group('chat index from projects + conversations', () {
    test('keeps only complete, live v3 chats, newest first', () {
      final index = buildIndex(
        projects: {
          'p2': {'name': 'Secondo', 'order': 2, 'synced_at': 1},
          'p1': {'name': 'Primo', 'order': 1, 'synced_at': 1},
          'gone': {'name': 'Eliminato', 'synced_at': 1, 'deleted_at': 9},
          'old': {'name': 'Mai sincronizzato'},
        },
        conversations: {
          'a': {...meta(), 'title': 'A', 'updated_at': 1, 'project_id': 'p1'},
          'b': {...meta(), 'title': 'B', 'updated_at': 3},
          'c': {...meta(), 'title': 'C', 'updated_at': 2, 'project_id': 'gone'},
          // Rule 1: first push unfinished, or not written by a v3 writer.
          'first-push': {'title': 'X', 'synced_at': 1, 'updated_at': 9},
          'v2': {'title': 'Y', 'message_count': 3, 'updated_at': 9},
          // Tombstone.
          'deleted': {...meta(deletedAt: 8), 'title': 'Z', 'updated_at': 9},
        },
        agents: {
          'lia': {'name': 'Lia', 'position': 1},
          'old': {'name': 'Ex', 'deleted_at': 4},
        },
      );
      expect(index.projects.keys, ['p1', 'p2']);
      expect(index.projects['p1']!['id'], 'p1');
      expect([for (final c in index.chats) c['id']], ['b', 'c', 'a']);
      final a = index.chats.last;
      expect(a['project_id'], 'p1');
      expect(a['project_name'], 'Primo');
      // A chat of a deleted project falls back to the recents.
      expect(index.chats[1]['project_id'], isNull);
      expect(index.chats[1]['project_name'], isNull);
      expect(index.agents.keys, ['lia']);
      expect(index.agents['lia']!['id'], 'lia');
    });

    test('agent and team chats are recognised for the agents section', () {
      expect(agentChat({'id': 'lia-direct', 'agent_id': 'lia'}), isTrue);
      expect(agentChat({'type': 'team_management', 'agent_id': null}), isTrue);
      expect(agentChat({'id': 'c', 'agent_id': null}), isFalse);
      expect(agentChat({'id': 'c'}), isFalse);
      expect(watchedAgent({'agent_id': 'lia'}), 'lia');
      expect(watchedAgent({'type': 'team_management'}), isNull);
    });

    test('older PCs are below relay protocol 11', () {
      expect(deviceProtocol({'protocol': 10.0}), 10);
      expect(deviceSupported({'protocol': 10}), isFalse);
      expect(deviceSupported({'protocol': 11}), isTrue);
      expect(deviceSupported({'protocol': '11'}), isFalse);
      expect(outdatedPcMessage, contains('Aggiorna AuraChat sul PC'));
    });
  });

  group('reader rules (contracts §1)', () {
    test('rule 1: no metadata, no count or no synced_at means wait', () {
      expect((planRead(null, []) as WaitRead).reason, 'missing');
      expect(
        (planRead({'synced_at': 1}, [message(0)]) as WaitRead).reason,
        'not_ready',
      );
      expect(
        (planRead(meta(synced: null), [message(0), message(1)]) as WaitRead)
            .reason,
        'not_ready',
      );
    });

    test('a tombstone is never read', () {
      expect(
        (planRead(meta(deletedAt: 1), [message(0), message(1)]) as WaitRead)
            .reason,
        'deleted',
      );
    });

    test(
      'rule 2: a writing lock inside the range blocks; an append does not',
      () {
        final docs = [message(0), message(1)];
        expect(
          (planRead(meta(writing: {'from': 1, 'epoch': 2}), docs) as WaitRead)
              .reason,
          'rewriting',
        );
        final append = planRead(meta(writing: {'from': 2, 'epoch': 1}), [
          ...docs,
          message(2),
        ]);
        expect((append as ReadHistory).positions, [0, 1]);
      },
    );

    test('rule 3: a message of a newer epoch waits for the rewrite', () {
      expect(
        (planRead(meta(), [message(0), message(1, epoch: 2)]) as WaitRead)
            .reason,
        'newer_epoch',
      );
      // Older epochs below the count are the current version's survivors.
      expect(
        planRead(meta(epoch: 3), [message(0, epoch: 1), message(1, epoch: 3)]),
        isA<ReadHistory>(),
      );
    });

    test('reads exactly 0..message_count, ignoring stale tails', () {
      final plan = planRead(meta(count: 2), [
        message(0),
        message(1),
        message(2, epoch: 5), // left over by a shorter rewrite
      ]);
      expect((plan as ReadHistory).positions, [0, 1]);
      expect(plan.version, metadataVersion(meta(count: 2)));
      expect(
        (planRead(meta(count: 3), [message(0), message(2)]) as WaitRead).reason,
        'incomplete',
      );
    });

    test(
      'the version stamp changes with every metadata field the rules use',
      () {
        final base = metadataVersion(meta());
        expect(metadataVersion(meta()), base);
        for (final changed in [
          meta(synced: 11),
          meta(epoch: 2),
          meta(count: 3),
          meta(updated: 6),
          meta(writing: {'from': 1}),
          meta(deletedAt: 1),
          {...meta(), 'rewritten_from': 0},
        ]) {
          expect(metadataVersion(changed), isNot(base));
        }
        expect(metadataVersion(null), '');
      },
    );
  });

  group('HistoryReader', () {
    late List<HistoryUpdate> updates;
    late List<Object> errors;
    late Json? server;
    late bool online;
    late int decodes;
    late Completer<void>? decodeGate;

    HistoryReader<Json> reader({Object? decodeError}) => HistoryReader<Json>(
      data: (doc) => doc,
      decode: (docs) async {
        decodes++;
        await decodeGate?.future;
        if (decodeError != null) throw decodeError;
        return docs;
      },
      reread: () async => online ? (meta: server, fromServer: true) : null,
      emit: updates.add,
      fail: errors.add,
    );

    setUp(() {
      updates = [];
      errors = [];
      server = meta();
      online = true;
      decodes = 0;
      decodeGate = null;
    });

    test(
      'emits a confirmed version after re-reading the same metadata',
      () async {
        final r = reader()
          ..metadata(meta())
          ..messages([message(0), message(1)]);
        await pumpEventQueue();
        expect(updates.single.messages, hasLength(2));
        expect(updates.single.confirmed, isTrue);
        r.close();
      },
    );

    test('waits for both listeners', () async {
      reader().messages([message(0), message(1)]);
      await pumpEventQueue();
      expect(updates, isEmpty);
    });

    test('rule 4: a version changed during the read is not shown', () async {
      server = meta(count: 3, epoch: 2);
      reader()
        ..metadata(meta())
        ..messages([message(0), message(1)]);
      await pumpEventQueue();
      expect(updates.single.messages, isNull);
      expect(updates.single.waiting, 'changed');
    });

    test(
      'cache snapshots and offline reads are shown but not confirmed',
      () async {
        reader()
          ..metadata(meta(), fromCache: true)
          ..messages([message(0), message(1)]);
        await pumpEventQueue();
        expect(updates.single.messages, hasLength(2));
        expect(updates.single.confirmed, isFalse);

        updates.clear();
        online = false;
        reader()
          ..metadata(meta())
          ..messages([message(0), message(1)]);
        await pumpEventQueue();
        expect(updates.single.messages, hasLength(2));
        expect(updates.single.confirmed, isFalse);
      },
    );

    test('rule violations keep the shown version', () async {
      reader()
        ..metadata(meta(writing: {'from': 0}))
        ..messages([message(0), message(1)]);
      await pumpEventQueue();
      expect(updates.single.messages, isNull);
      expect(updates.single.waiting, 'rewriting');
      expect(decodes, 0);
    });

    test('missing chunk parts wait and retry', () async {
      reader(decodeError: StateError('incomplete_message'))
        ..metadata(meta())
        ..messages([message(0), message(1)]);
      await pumpEventQueue();
      expect(updates.single.waiting, 'parts');
      expect(errors, isEmpty);
    });

    test('a decode failure that is not a rule is reported', () async {
      reader(decodeError: const FormatException('bad json'))
        ..metadata(meta())
        ..messages([message(0), message(1)]);
      await pumpEventQueue();
      expect(updates, isEmpty);
      expect(errors.single, isA<FormatException>());
    });

    test(
      'snapshots arriving during a read restart it on the newest version',
      () async {
        decodeGate = Completer<void>();
        final r = reader()
          ..metadata(meta())
          ..messages([message(0), message(1)]);
        await pumpEventQueue();
        server = meta(count: 3, epoch: 2);
        r
          ..metadata(meta(count: 3, epoch: 2))
          ..messages([message(0), message(1), message(2)]);
        decodeGate!.complete();
        await pumpEventQueue();
        // The stale read is dropped silently; only the newest version shows.
        expect(updates.where((u) => u.messages != null), hasLength(1));
        expect(updates.last.messages, hasLength(3));
        expect(updates.last.confirmed, isTrue);
        expect(decodes, 2);
      },
    );

    test('nothing is emitted after close', () async {
      decodeGate = Completer<void>();
      final r = reader()
        ..metadata(meta())
        ..messages([message(0), message(1)]);
      await pumpEventQueue();
      r.close();
      decodeGate!.complete();
      await pumpEventQueue();
      expect(updates, isEmpty);
    });
  });

  group('assembleMessages', () {
    // One chat open on the phone: the headers of two large messages and one
    // small one, as `sync.rs::message_writes` writes them.
    List<Json> headers({int epoch = 1}) => [
      message(0),
      {'sequence': 1, 'epoch': epoch, 'chunked': true, 'part_count': 2},
      {'sequence': 2, 'epoch': epoch, 'chunked': true, 'part_count': 1},
    ];
    late List<Map<int, int>> asked;
    Future<Map<int, List<String?>>> parts(Map<int, int> wanted) async {
      asked.add(wanted);
      return {
        for (final index in wanted.keys)
          index: index == 1
              ? ['{"sequence":1,"content":"gran', 'de"}']
              : ['{"sequence":2,"content":"anche"}'],
      };
    }

    setUp(() => asked = []);

    test('reassembles the chunked messages and leaves the others', () async {
      final out = await assembleMessages(headers(), fetchParts: parts);
      expect([for (final m in out) m['content']], ['m0', 'grande', 'anche']);
      // Every message still to be read is asked for in one go, not one at a time.
      expect(asked, [
        {1: 2, 2: 1},
      ]);
    });

    test('a later snapshot of the same chat reads nothing again', () async {
      final cache = <String, Json>{};
      await assembleMessages(headers(), fetchParts: parts, cache: cache);
      asked.clear();
      final out = await assembleMessages(
        [...headers(), message(3)],
        fetchParts: parts,
        cache: cache,
      );
      expect(asked, isEmpty, reason: 'the large messages are already decoded');
      expect([for (final m in out) m['content']], ['m0', 'grande', 'anche', 'm3']);
      expect(cache, hasLength(2));
    });

    test('a rewritten message is read again, and the old one dropped', () async {
      final cache = <String, Json>{};
      await assembleMessages(headers(), fetchParts: parts, cache: cache);
      asked.clear();
      await assembleMessages(headers(epoch: 2), fetchParts: parts, cache: cache);
      expect(asked, [
        {1: 2, 2: 1},
      ]);
      expect(cache.keys, ['1/2', '2/2']);
    });

    test('missing parts stop the read, and nothing is cached', () async {
      final cache = <String, Json>{};
      expect(
        () => assembleMessages(
          headers(),
          cache: cache,
          fetchParts: (wanted) async => {1: ['{"sequence":1']},
        ),
        throwsA(isA<StateError>()),
      );
      await pumpEventQueue();
      expect(cache, isEmpty);
    });

    test('a part belonging to another message is refused', () async {
      expect(
        () => assembleMessages(
          [headers()[1]],
          fetchParts: (wanted) async => {
            0: ['{"sequence":9}', ''],
          },
        ),
        throwsA(isA<StateError>()),
      );
    });

    test('an invalid part count is refused before any read', () async {
      expect(
        () => assembleMessages(
          [
            {'sequence': 0, 'epoch': 1, 'chunked': true, 'part_count': 0},
          ],
          fetchParts: parts,
        ),
        throwsA(isA<StateError>()),
      );
      expect(asked, isEmpty);
    });
  });
}

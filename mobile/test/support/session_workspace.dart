import 'dart:async';

import 'package:aurachat_mobile/app.dart';
import 'package:aurachat_mobile/companion.dart';
import 'package:aurachat_mobile/prompt_edit.dart';
import 'package:aurachat_mobile/ui.dart';
import 'package:cloud_firestore/cloud_firestore.dart';
import 'package:firebase_auth/firebase_auth.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

typedef Json = Map<String, dynamic>;

/// Only transport and OS notifications are replaced; the screen is Workspace.
class SessionWorkspace {
  SessionWorkspace(List<Json> messages, {this.id = 'lia-direct'})
    : api = SessionCompanion(messages, id);

  final String id;
  final SessionCompanion api;

  Future<void> mount(
    WidgetTester tester, {
    Key? previewKey,
    Locale locale = const Locale('it'),
    bool openChat = true,
  }) async {
    tester.platformDispatcher.localeTestValue = locale;
    addTearDown(tester.platformDispatcher.clearLocaleTestValue);
    SharedPreferences.setMockInitialValues({});
    await tester.pumpWidget(
      RepaintBoundary(
        key: previewKey,
        child: MaterialApp(
          debugShowCheckedModeBanner: false,
          theme: auraTheme(),
          home: Workspace(
            user: _User(),
            companion: api,
            notifications: _Notifications(),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    if (!openChat) return;
    // The home is the Dashboard: the drawer's library is the only one.
    tester
        .widget<ChatLibrary>(find.byType(ChatLibrary, skipOffstage: false))
        .onSelect(api.chat);
    await tester.pumpAndSettle();
  }

  Future<void> dispose(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
    await api.dispose();
  }
}

class SessionCompanion extends Fake implements Companion {
  SessionCompanion(this.messages, this.id);
  final String id;
  List<Json> messages;
  Json? live;
  final historyChanges = StreamController<HistoryUpdate>.broadcast();
  final liveChanges = StreamController<QuerySnapshot<Json>>.broadcast();
  final controls =
      <({String device, String conversation, String action, Json arguments})>[];
  Completer<Json>? closeReply;
  Map<String, Json> projectFixtures = {}, extraChats = {};
  String? avatarUrl;
  int unread = 0;

  Json get chat => {
    'id': id,
    'agent_id': 'lia',
    'title': 'Lia',
    'message_count': messages.length,
    'synced_at': 1,
    'updated_at': 1,
  };

  void updateHistory(List<Json> next) {
    messages = next;
    historyChanges.add(HistoryUpdate.read(next, confirmed: true));
  }

  void updateLive(Json? next) {
    live = next;
    liveChanges.add(_QuerySnapshot({id: ?next}));
  }

  @override
  CollectionReference<Json> get devices => _Collection({
    'fixture-pc': {
      'name': 'PC di prova',
      'protocol': 11,
      'remote_enabled': true,
      'last_seen': DateTime.now().millisecondsSinceEpoch,
    },
  });

  @override
  Stream<QuerySnapshot<Json>> get projects =>
      Stream.value(_QuerySnapshot(projectFixtures));

  @override
  Stream<QuerySnapshot<Json>> get conversations =>
      Stream.value(_QuerySnapshot({id: chat, ...extraChats}));

  @override
  Stream<QuerySnapshot<Json>> get agents => Stream.value(
    _QuerySnapshot({
      'lia': {
        'name': 'Lia',
        'avatar_text': 'L',
        'avatar_color': '#9b7aff',
        'avatar_url': avatarUrl,
        'unread': unread,
      },
    }),
  );

  @override
  Stream<QuerySnapshot<Json>> questions(String device) =>
      Stream.value(_QuerySnapshot({}));

  @override
  Stream<QuerySnapshot<Json>> liveTurns(String device) async* {
    yield _QuerySnapshot({id: ?live});
    yield* liveChanges.stream;
  }

  @override
  Stream<HistoryUpdate> history(String id) async* {
    yield HistoryUpdate.read(messages, confirmed: true);
    yield* historyChanges.stream;
  }

  @override
  Future<Json> control(
    String device,
    String conversation,
    String action,
    Json arguments,
  ) async {
    controls.add((
      device: device,
      conversation: conversation,
      action: action,
      arguments: arguments,
    ));
    if (action == 'agent_mark_read') return {'read': true};
    if (action != 'close_session') throw StateError('Unexpected $action');
    return closeReply?.future ?? Future.value({});
  }

  @override
  Future<String> send(
    String device,
    String conversation,
    String content, {
    bool newConversation = false,
    String? project,
    String action = 'chat',
    Json extra = const {},
    List<Json> attachments = const [],
    ({SavedPromptEdit prompt, bool Function() current})? edit,
  }) async {
    if (action != 'watch') throw StateError('Unexpected $action');
    return 'fixture-watch';
  }

  Future<void> dispose() async {
    await historyChanges.close();
    await liveChanges.close();
  }
}

class _User extends Fake implements User {
  @override
  String get uid => 'session-fixture';
  @override
  String get email => 'fixture@example.invalid';
}

class _Notifications extends PushNotifications {
  @override
  Future<void> bind(String uid) async {}
}

// ignore: subtype_of_sealed_class
class _Collection extends Fake implements CollectionReference<Json> {
  _Collection(this.values);
  final Map<String, Json> values;
  @override
  Stream<QuerySnapshot<Json>> snapshots({
    bool includeMetadataChanges = false,
    ListenSource source = ListenSource.defaultSource,
  }) => Stream.value(_QuerySnapshot(values));
  @override
  DocumentReference<Json> doc([String? path]) => _Document();
}

// ignore: subtype_of_sealed_class
class _Document extends Fake implements DocumentReference<Json> {
  @override
  CollectionReference<Json> collection(String collectionPath) =>
      _Collection({});
}

// ignore: subtype_of_sealed_class
class _QuerySnapshot extends Fake implements QuerySnapshot<Json> {
  _QuerySnapshot(Map<String, Json> values)
    : docs = [
        for (final entry in values.entries)
          _QueryDocument(entry.key, entry.value),
      ];
  @override
  final List<QueryDocumentSnapshot<Json>> docs;
  @override
  List<DocumentChange<Json>> get docChanges => [];
  @override
  SnapshotMetadata get metadata => _Metadata();
}

// ignore: subtype_of_sealed_class
class _QueryDocument extends Fake implements QueryDocumentSnapshot<Json> {
  _QueryDocument(this.id, this.value);
  @override
  final String id;
  final Json value;
  @override
  Json data() => value;
}

class _Metadata extends Fake implements SnapshotMetadata {
  @override
  bool get isFromCache => false;
}

import 'dart:async';
import 'dart:convert';
import 'dart:isolate';
import 'dart:ui' show DartPluginRegistrant;
import 'package:agent_shortcuts/agent_shortcuts.dart';
import 'package:cloud_firestore/cloud_firestore.dart';
import 'package:firebase_auth/firebase_auth.dart';
import 'package:firebase_core/firebase_core.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:uuid/uuid.dart';
import 'agent_push.dart';
import 'history_v3.dart';
import 'prompt_edit.dart';

export 'history_v3.dart' show HistoryUpdate;

/// Opzioni dell'app Android. Non usarle su iOS: un appId `:android:` è
/// invalido per Firebase iOS e fa terminare l'app all'avvio.
const androidFirebaseOptions = FirebaseOptions(
  apiKey: 'AIzaSyB-fMMzxv-83F3s-1uY0wtUk4SCv3QmT44',
  appId: '1:840348621130:android:7b61fb11b72a72b25e09b3',
  messagingSenderId: '840348621130',
  projectId: 'auralisys-chat',
);

Future<void> ensureFirebase() async {
  if (Firebase.apps.isNotEmpty) return;
  // Vedi startAuraChat: le opzioni esplicite valgono solo per Android.
  if (defaultTargetPlatform == TargetPlatform.android) {
    await Firebase.initializeApp(options: androidFirebaseOptions);
  } else {
    await Firebase.initializeApp();
  }
}

/// The signed-in user once auth has restored it in this isolate.
Future<User?> restoredUser() async =>
    FirebaseAuth.instance.currentUser ??
    await FirebaseAuth.instance.authStateChanges().first.timeout(
      const Duration(seconds: 5),
      onTimeout: () => null,
    );

Future<void> initializeNotifications(
  FlutterLocalNotificationsPlugin local, {
  DidReceiveNotificationResponseCallback? onResponse,
}) async {
  await local.initialize(
    settings: InitializationSettings(
      android: const AndroidInitializationSettings('ic_notification'),
      // Il permesso viene chiesto solo dopo il login, in bind().
      iOS: DarwinInitializationSettings(
        requestAlertPermission: false,
        requestSoundPermission: false,
        requestBadgePermission: false,
        notificationCategories: [agentDarwinCategory],
      ),
    ),
    onDidReceiveNotificationResponse: onResponse,
    onDidReceiveBackgroundNotificationResponse: agentNotificationResponse,
  );
  final android = local
      .resolvePlatformSpecificImplementation<
        AndroidFlutterLocalNotificationsPlugin
      >();
  await android?.createNotificationChannel(PushNotifications.channel);
  await android?.createNotificationChannel(agentChannel);
}

@pragma('vm:entry-point')
Future<void> backgroundMessage(RemoteMessage message) async {
  DartPluginRegistrant.ensureInitialized();
  await ensureFirebase();
  // Android receives agent notices data-only and draws them; iOS shows the
  // APNs alert itself.
  if (defaultTargetPlatform != TargetPlatform.android) return;
  final push = AgentPush.fromData(message.data);
  if (push == null || (await restoredUser())?.uid != push.uid) return;
  final local = FlutterLocalNotificationsPlugin();
  await initializeNotifications(local);
  await showAgentPush(local, push);
}

/// «Rispondi» on an agent notification, also when the app is not running.
@pragma('vm:entry-point')
Future<void> agentNotificationResponse(NotificationResponse response) async {
  final reply = agentReply(response.actionId, response.input, response.payload);
  if (reply == null) return;
  DartPluginRegistrant.ensureInitialized();
  await sendAgentReply(FlutterLocalNotificationsPlugin(), reply);
}

/// Sends a notification reply to the PC as a chat message of that chat.
Future<void> sendAgentReply(
  FlutterLocalNotificationsPlugin local,
  ({AgentPush push, String text}) reply,
) async {
  final push = reply.push;
  try {
    await ensureFirebase();
    final user = await restoredUser();
    // Never send for another account signed in after the push.
    if (user == null || user.uid != push.uid) {
      throw StateError('account');
    }
    await Companion(user.uid).send(push.device, push.conversation, reply.text);
    await showAgentReply(local, push, reply.text);
  } catch (_) {
    await showAgentReply(
      local,
      push,
      'Risposta non inviata: apri AuraChat e riprova. «${reply.text}»',
    );
  }
}

String friendlyError(Object error) {
  if (error is EditUnavailable) return EditUnavailable.message;
  if (error.toString().contains('GoogleService-Info.plist')) {
    return 'Configurazione iOS mancante: aggiungi GoogleService-Info.plist al target Runner.';
  }
  if (error is FirebaseException) {
    return switch (error.code) {
      'invalid-credential' ||
      'wrong-password' ||
      'user-not-found' => 'Email o password non corretta.',
      'invalid-email' => 'Controlla l’indirizzo email.',
      'too-many-requests' => 'Troppi tentativi. Attendi prima di riprovare.',
      'network-request-failed' ||
      'unavailable' => 'Connessione assente. Controlla la rete e riprova.',
      'permission-denied' =>
        'Accesso ai dati negato. Controlla le regole Firebase.',
      _ => 'Operazione non riuscita (${error.code}). Riprova.',
    };
  }
  return 'Operazione non riuscita. Riprova.';
}

bool deviceOnline(Map<String, dynamic> device, [int? now]) =>
    device['remote_enabled'] == true &&
    (now ?? DateTime.now().millisecondsSinceEpoch) -
            ((device['last_seen'] as num?)?.toInt() ?? 0) <
        45000;

String? onlineDeviceReplacement(
  List<Map<String, dynamic>> devices,
  String? selected, [
  int? now,
]) {
  final current = devices
      .where((device) => device['id'] == selected)
      .firstOrNull;
  if (current == null || deviceOnline(current, now)) return null;
  final name = (current['name'] as String? ?? '').trim().toLowerCase();
  if (name.isEmpty) return null;
  final matches = devices
      .where(
        (device) =>
            device['id'] != selected &&
            device['identity_version'] == 2 &&
            (device['name'] as String? ?? '').trim().toLowerCase() == name &&
            deviceOnline(device, now),
      )
      .toList();
  return matches.length == 1 ? matches.single['id'] as String : null;
}

/// The PC to use: [current] (or the saved one) while it runs relay
/// protocol 11+, else the most recently seen PC that does (devices are
/// sorted by `last_seen`). With none, [current] stays so the app can say
/// to update AuraChat on it.
String? preferredDevice(List<Map<String, dynamic>> devices, String? current) {
  final selected = devices.where((d) => d['id'] == current).firstOrNull;
  if (selected != null && deviceSupported(selected)) return current;
  return devices.where(deviceSupported).firstOrNull?['id'] as String? ??
      current ??
      devices.firstOrNull?['id'] as String?;
}

/// A live turn is shown only while it is running and the desktop keeps it fresh.
bool liveTurnRunning(Map<String, dynamic>? turn, [int? now]) =>
    turn != null &&
    turn['status'] == 'running' &&
    (now ?? DateTime.now().millisecondsSinceEpoch) -
            ((turn['updated_at'] as num?)?.toInt() ?? 0) <
        20000;

/// The user bubble of a turn started on the desktop, with its small image
/// previews. Null while the phone already shows that message.
Map<String, dynamic>? liveUserBubble(
  Map<String, dynamic>? turn,
  List<Map<String, dynamic>> messages, {
  required bool requested,
  String? pending,
}) {
  if (turn == null) return null;
  final text = turn['user_content'] as String? ?? '';
  final files = switch (turn['user_message']) {
    {'attachments': final List<dynamic> files} => files,
    _ => const [],
  };
  final shown = text.trim().isNotEmpty
      ? !(requested && pending == text) &&
            !messages.any((m) => m['role'] == 'user' && m['content'] == text)
      // Without text, content cannot tell this turn's saved message apart.
      : files.isNotEmpty &&
            !requested &&
            messages.lastOrNull?['role'] != 'user';
  return shown ? {'role': 'user', 'content': text, 'attachments': files} : null;
}

/// Desktops from protocol 10 read phone attachments from `attachment_parts`.
const attachmentProtocol = 10;

/// The open chat is re-signalled at most every 4 minutes; the desktop keeps
/// its pushes enabled for 30 minutes after the last signal.
const watchIntervalMs = 240000;

bool watchDue(int? last, int now) =>
    last == null || now - last >= watchIntervalMs;

/// The `watch` request for the open chat. An agent chat also carries its
/// `agent_id`, so the PC follows the agent for 30 minutes: its notices from
/// any chat it follows reach the phone, as `PushWatches` and the Functions
/// gate decide (contracts §4.6).
Map<String, dynamic> watchExtra(Map<String, dynamic>? chat) => {
  'agent_id': ?watchedAgent(chat),
};

/// Error reported by the desktop speech model during remote dictation.
class DictationException implements Exception {
  DictationException(this.code);
  final String code;
  @override
  String toString() => code;
}

class Companion {
  Companion(this.uid, {FirebaseFirestore? firestore})
    : db = firestore ?? FirebaseFirestore.instance;
  final String uid;
  final FirebaseFirestore db;
  DocumentReference<Map<String, dynamic>> get user =>
      db.collection('users').doc(uid);
  CollectionReference<Map<String, dynamic>> get devices =>
      user.collection('devices');
  // v3 index (contracts §4.7): never `companion/state`.
  Stream<QuerySnapshot<Map<String, dynamic>>> get projects =>
      user.collection('projects').snapshots();
  Stream<QuerySnapshot<Map<String, dynamic>>> get conversations =>
      user.collection('conversations').snapshots();
  Stream<QuerySnapshot<Map<String, dynamic>>> get agents =>
      user.collection('agents').snapshots();
  Stream<QuerySnapshot<Map<String, dynamic>>> liveTurns(String device) =>
      devices
          .doc(device)
          .collection('live_turns')
          .snapshots(includeMetadataChanges: true);
  Stream<QuerySnapshot<Map<String, dynamic>>> questions(String device) =>
      devices.doc(device).collection('questions').snapshots();

  /// An open chat under the reader rules of contracts §1: complete versions
  /// only, confirmed by re-reading the metadata from the server.
  Stream<HistoryUpdate> history(String id) {
    final chat = user.collection('conversations').doc(id);
    final subscriptions = <StreamSubscription<dynamic>>[];
    // Lives as long as the chat stays open: every snapshot decodes the whole
    // version, so without it the large messages were read and parsed again
    // each time one new message arrived.
    final chunks = <String, Map<String, dynamic>>{};
    HistoryReader<DocumentSnapshot<Map<String, dynamic>>>? reader;
    Timer? retry;
    late final StreamController<HistoryUpdate> controller;
    controller = StreamController<HistoryUpdate>(
      onListen: () {
        final current = reader = HistoryReader(
          data: (doc) => doc.data() ?? const {},
          decode: (docs) => decodeMessages(docs, cache: chunks),
          reread: () async {
            try {
              final fresh = await chat.get(
                const GetOptions(source: Source.server),
              );
              return (
                meta: fresh.data(),
                fromServer: !fresh.metadata.isFromCache,
              );
            } on FirebaseException {
              return null;
            }
          },
          emit: (update) {
            if (controller.isClosed) return;
            controller.add(update);
            if (update.waiting == 'parts') {
              retry?.cancel();
              retry = Timer(const Duration(seconds: 2), () => reader?.retry());
            }
          },
          fail: (error) {
            if (!controller.isClosed) controller.addError(error);
          },
        );
        subscriptions
          ..add(
            chat
                .snapshots(includeMetadataChanges: true)
                .listen(
                  (snapshot) => current.metadata(
                    snapshot.data(),
                    fromCache: snapshot.metadata.isFromCache,
                  ),
                  onError: controller.addError,
                ),
          )
          ..add(
            chat
                .collection('messages')
                .orderBy('sequence')
                .snapshots(includeMetadataChanges: true)
                .listen(
                  (snapshot) => current.messages(
                    snapshot.docs,
                    fromCache: snapshot.metadata.isFromCache,
                  ),
                  onError: controller.addError,
                ),
          );
      },
      onCancel: () async {
        reader?.close();
        retry?.cancel();
        chunks.clear();
        for (final subscription in subscriptions) {
          await subscription.cancel();
        }
      },
    );
    return controller.stream;
  }

  CollectionReference<Map<String, dynamic>> requests(String device) =>
      devices.doc(device).collection('requests');
  Future<String> send(
    String device,
    String conversation,
    String content, {
    bool newConversation = false,
    String? project,
    String action = 'chat',
    Map<String, dynamic> extra = const {},
    List<Map<String, dynamic>> attachments = const [],
    ({SavedPromptEdit prompt, bool Function() current})? edit,
  }) async {
    if (edit != null) {
      final prompt = edit.prompt;
      if (newConversation ||
          action != 'chat' ||
          !SavedPromptEdit.answered(prompt.history, prompt.index) ||
          prompt.attachmentProblem != null ||
          !prompt.accepts(content)) {
        throw const EditUnavailable();
      }
      attachments = prompt.attachments;
    }
    // One document per attachment: a few photos together would exceed the
    // 1 MiB Firestore document limit.
    final parts = [for (final _ in attachments) requests(device).doc()];
    final request = requests(device).doc();
    Map<String, dynamic> partData(int i) => {
      'conversation_id': conversation,
      'content': '',
      'action': 'attachment',
      'status': 'attachment',
      'created_at': DateTime.now().millisecondsSinceEpoch,
      'attachment': attachments[i],
    };
    final envelope = {
      'conversation_id': conversation,
      'content': content,
      'new_conversation': newConversation,
      'project_id': project,
      'action': action,
      'created_at': DateTime.now().millisecondsSinceEpoch,
      'status': 'pending',
      if (parts.isNotEmpty)
        'attachment_parts': [for (final part in parts) part.id],
      ...extra,
      if (edit != null) 'edit_index': edit.prompt.index,
    };
    if (edit != null) {
      // Unlike an append, a positional edit must never sit in the offline
      // write queue. Check the server and publish parts + request atomically.
      final target = devices.doc(device);
      final chat = user.collection('conversations').doc(conversation);
      final prompt = edit.prompt;
      await db.runTransaction<void>((tx) async {
        final pc = (await tx.get(target)).data();
        final protocol = pc?['protocol'];
        final meta = (await tx.get(chat)).data();
        if (pc == null ||
            !deviceOnline(pc) ||
            protocol is! int ||
            protocol < SavedPromptEdit.protocol ||
            protocol < relayProtocol ||
            parts.isNotEmpty && protocol < attachmentProtocol ||
            !metadataReady(meta) ||
            deleted(meta!) ||
            historyRewriting(meta) ||
            !prompt.matchesMetadata(meta) ||
            (await tx.get(
                  target.collection('live_turns').doc(conversation),
                )).data()?['status'] ==
                'running') {
          throw const EditUnavailable();
        }
        final doc = chat
            .collection('messages')
            .doc('m${prompt.index.toString().padLeft(12, '0')}');
        final header = (await tx.get(doc)).data();
        Object? stored = header;
        if (header?['chunked'] == true) {
          final count = header?['part_count'];
          if (count is! int ||
              count < 1 ||
              count > 16 ||
              header?['sequence'] != prompt.index) {
            throw const EditUnavailable();
          }
          final json = StringBuffer();
          for (var i = 0; i < count; i++) {
            final part = doc
                .collection('parts')
                .doc('p${i.toString().padLeft(6, '0')}');
            final chunk = (await tx.get(part)).data()?['data'];
            if (chunk is! String) throw const EditUnavailable();
            json.write(chunk);
          }
          stored = jsonDecode(json.toString());
        }
        if (!prompt.matchesOriginal(stored) || !edit.current()) {
          throw const EditUnavailable();
        }
        for (var i = 0; i < parts.length; i++) {
          tx.set(parts[i], partData(i));
        }
        tx.set(request, envelope);
      }, maxAttempts: 1);
      return request.id;
    }
    try {
      await Future.wait([
        for (var i = 0; i < parts.length; i++) parts[i].set(partData(i)),
      ]);
      await request.set(envelope);
    } catch (_) {
      discardParts(device, [for (final part in parts) part.id]);
      rethrow;
    }
    return request.id;
  }

  /// The PC deletes attachment parts once read; this covers requests it will
  /// never read. Not awaited: offline deletes complete only on reconnect.
  void discardParts(String device, Object? ids) {
    if (ids is! List) return;
    for (final id in ids.whereType<String>()) {
      requests(device).doc(id).delete().ignore();
    }
  }

  Future<Map<String, dynamic>> control(
    String device,
    String conversation,
    String action,
    Map<String, dynamic> arguments,
  ) async {
    final id = await send(
      device,
      conversation,
      '',
      action: action,
      extra: arguments,
    );
    final snapshot = await requests(device)
        .doc(id)
        .snapshots()
        .firstWhere(
          (s) => [
            'completed',
            'failed',
            'cancelled',
          ].contains(s.data()?['status']),
        )
        .timeout(
          Duration(
            seconds: action == 'skill_install'
                ? 210
                : action == 'project_git'
                ? 180
                : 45,
          ),
          onTimeout: () => throw StateError(
            'Esito non confermato. Controlla sul PC prima di riprovare.',
          ),
        );
    final data = snapshot.data();
    if (data?['status'] != 'completed') {
      throw StateError(
        (data?['error'] ?? 'Operazione annullata sul PC').toString(),
      );
    }
    final result = data?['result'];
    if (result == null) return {};
    if (result is! Map) throw StateError('Risposta del PC non valida.');
    return Map<String, dynamic>.from(result);
  }

  /// Uploads a 16 kHz mono WAV in Firestore-sized parts, asks the desktop to
  /// transcribe it and returns the recognised text.
  Future<String> transcribe(
    String device,
    String conversation,
    Uint8List audio,
    String language,
  ) async {
    const partBytes = 500000;
    final parts = <String>[];
    var terminal = false;
    try {
      for (var offset = 0; offset < audio.length; offset += partBytes) {
        final end = offset + partBytes < audio.length
            ? offset + partBytes
            : audio.length;
        final part = requests(device).doc();
        await part.set({
          'conversation_id': conversation,
          'content': '',
          'action': 'audio',
          'status': 'audio',
          'created_at': DateTime.now().millisecondsSinceEpoch,
          'audio': base64Encode(audio.sublist(offset, end)),
        });
        parts.add(part.id);
      }
      final request = requests(device).doc();
      await request.set({
        'conversation_id': conversation,
        'content': '',
        'new_conversation': false,
        'action': 'transcribe',
        'created_at': DateTime.now().millisecondsSinceEpoch,
        'status': 'pending',
        'audio_parts': parts,
        'language': language,
      });
      final snapshot = await request
          .snapshots()
          .firstWhere(
            (value) =>
                ['completed', 'failed'].contains(value.data()?['status']),
          )
          .timeout(const Duration(seconds: 180));
      terminal = true;
      final data = snapshot.data() ?? {};
      if (data['status'] != 'completed') {
        throw DictationException(
          (data['error'] ?? 'transcription_failed').toString(),
        );
      }
      final result = data['result'];
      final text = result is Map ? result['text'] : null;
      if (text is! String || text.trim().isEmpty) {
        throw DictationException('speech_silence');
      }
      return text.trim();
    } finally {
      // On timeout the desktop may still be reading the parts: leave them.
      if (terminal) {
        for (final id in parts) {
          try {
            await requests(device).doc(id).delete();
          } catch (_) {}
        }
      }
    }
  }

  /// Message documents to messages. A chunked message is reassembled from
  /// its first `part_count` parts: a shorter rewrite can leave stale parts
  /// after them (desktop `sync.rs::fetch_messages`). The parts of every
  /// chunked message are read together instead of one message at a time, and
  /// [cache] keeps what each one decoded to, so the next snapshot of the same
  /// chat does not read and parse the whole history again.
  Future<List<Map<String, dynamic>>> decodeMessages(
    List<DocumentSnapshot<Map<String, dynamic>>> docs, {
    ChunkCache? cache,
  }) => assembleMessages(
    [for (final doc in docs) doc.data() ?? const <String, dynamic>{}],
    cache: cache,
    parse: _parseInBackground,
    fetchParts: (wanted) async {
      final reads = await Future.wait([
        for (final index in wanted.keys)
          docs[index].reference
              .collection('parts')
              .orderBy(FieldPath.documentId)
              .get(),
      ]);
      return {
        for (final (position, index) in wanted.keys.indexed)
          index: [
            for (final part in reads[position].docs)
              part.data()['data'] is String
                  ? part.data()['data'] as String
                  : null,
          ],
      };
    },
  );

  /// A chunked message is at least 900 KB of JSON: parsing it where the
  /// interface runs dropped frames for as long as it took.
  static Future<Map<String, dynamic>> _parseInBackground(String source) =>
      Isolate.run(() => Map<String, dynamic>.from(jsonDecode(source) as Map));
}

class NotificationTarget {
  const NotificationTarget({
    required this.uid,
    required this.conversation,
    required this.device,
  });
  final String uid, conversation, device;

  static NotificationTarget? fromActivityLink(Uri uri) {
    if (uri.scheme != 'aurachat' ||
        uri.authority != 'turn' ||
        uri.path.isNotEmpty ||
        !uri.queryParameters.containsKey('device_id')) {
      return null;
    }
    final target = fromData(uri.queryParameters);
    return target == null || target.device.isEmpty ? null : target;
  }

  static NotificationTarget? fromData(Map<String, dynamic> data) {
    final uid = data['uid'], conversation = data['conversation_id'];
    final device = data['device_id'] ?? '';
    bool valid(Object? value) =>
        value is String &&
        value.isNotEmpty &&
        value.length <= 1500 &&
        !value.contains('/') &&
        value != '.' &&
        value != '..';
    if (!valid(uid) ||
        !valid(conversation) ||
        device is! String ||
        device.isNotEmpty && !valid(device) ||
        data['kind'] == 'transcription') {
      return null;
    }
    return NotificationTarget(
      uid: uid as String,
      conversation: conversation as String,
      device: device,
    );
  }

  static NotificationTarget? fromPayload(String? payload) {
    if (payload == null) return null;
    try {
      final data = jsonDecode(payload);
      return data is Map<String, dynamic> ? fromData(data) : null;
    } on FormatException {
      return null;
    }
  }

  String get payload => jsonEncode({
    'uid': uid,
    'conversation_id': conversation,
    'device_id': device,
  });
}

bool showForegroundNotification(
  Map<String, dynamic> data, {
  required String? uid,
  required bool foreground,
  required String? visibleConversation,
  required String? visibleDevice,
}) =>
    uid != null &&
    data['uid'] == uid &&
    data['kind'] != 'transcription' &&
    !(foreground &&
        (data['kind'] == 'chat' || data['agent_id'] is String) &&
        visibleConversation != null &&
        data['conversation_id'] == visibleConversation &&
        (data['device_id'] == null ||
            data['device_id'] == '' ||
            data['device_id'] == visibleDevice));

class PushNotifications {
  final target = ValueNotifier<NotificationTarget?>(null);
  final warning = ValueNotifier<String?>(null);
  final local = FlutterLocalNotificationsPlugin();
  final _subscriptions = <StreamSubscription<dynamic>>[];
  String? _uid, _installation;
  String? _fid;
  Completer<void>? _registration;
  bool _binding = false;
  String? visibleConversation, visibleDevice;
  bool foreground = true;
  final _shown = <String>{};
  void open(NotificationTarget? notification) {
    if (notification != null) target.value = notification;
  }

  static const channel = AndroidNotificationChannel(
    'aurachat_completion',
    'Attività completate',
    description: 'Risposte e richieste di approvazione',
    importance: Importance.high,
  );
  Future<void> initialize() async {
    await initializeNotifications(
      local,
      onResponse: (response) {
        final reply = agentReply(
          response.actionId,
          response.input,
          response.payload,
        );
        if (reply != null) {
          unawaited(sendAgentReply(local, reply));
          return;
        }
        open(NotificationTarget.fromPayload(response.payload));
      },
    );
    final launch = await local.getNotificationAppLaunchDetails();
    if (launch?.didNotificationLaunchApp == true) {
      open(
        NotificationTarget.fromPayload(launch?.notificationResponse?.payload),
      );
    }
    FirebaseMessaging.onBackgroundMessage(backgroundMessage);
    _subscriptions.add(
      FirebaseMessaging.onMessage.listen((message) async {
        if (!showForegroundNotification(
          message.data,
          uid: _uid,
          foreground: foreground,
          visibleConversation: visibleConversation,
          visibleDevice: visibleDevice,
        )) {
          return;
        }
        final id =
            message.data['event_id'] ?? message.messageId ?? const Uuid().v4();
        if (_shown.contains(id)) return;
        _shown.add(id);
        if (_shown.length > 500) _shown.remove(_shown.first);
        try {
          final agent = AgentPush.fromData(message.data);
          if (agent != null) {
            await showAgentPush(local, agent);
            return;
          }
          await local.show(
            id: stableNotificationId(id),
            title: message.notification?.title ?? 'AuraChat',
            body: message.notification?.body,
            notificationDetails: NotificationDetails(
              android: AndroidNotificationDetails(
                'aurachat_completion',
                'Attività completate',
                importance: Importance.high,
                priority: Priority.high,
                tag: id,
              ),
              iOS: const DarwinNotificationDetails(),
            ),
            payload: NotificationTarget.fromData(message.data)?.payload,
          );
        } catch (error) {
          _shown.remove(id);
          warning.value = 'Visualizzazione notifiche: ${friendlyError(error)}';
        }
      }),
    );
    _subscriptions.add(
      FirebaseMessaging.onMessageOpenedApp.listen((message) {
        // A tap can precede auth restoration; the workspace checks ownership.
        open(NotificationTarget.fromData(message.data));
      }),
    );
    final initial = await FirebaseMessaging.instance.getInitialMessage();
    if (initial != null && target.value == null) {
      open(NotificationTarget.fromData(initial.data));
    }
    _subscriptions.add(
      FirebaseMessaging.instance.onRegistered.listen((fid) async {
        _fid = fid;
        try {
          await _register(fid);
          if (_registration?.isCompleted == false) _registration!.complete();
        } catch (error) {
          warning.value = 'Registrazione notifiche: ${friendlyError(error)}';
          if (_registration?.isCompleted == false) {
            _registration!.completeError(error);
          }
        }
      }),
    );
  }

  Future<void> bind(String uid) async {
    if (_binding) return;
    _binding = true;
    _uid = uid;
    try {
      final prefs = await SharedPreferences.getInstance();
      _installation = prefs.getString('installation_id') ?? const Uuid().v4();
      await prefs.setString('installation_id', _installation!);
      final permission = await FirebaseMessaging.instance.requestPermission(
        alert: true,
        badge: true,
        sound: true,
      );
      // Foreground delivery uses our local native notification on both platforms.
      await FirebaseMessaging.instance
          .setForegroundNotificationPresentationOptions(
            alert: false,
            badge: false,
            sound: false,
          );
      if (permission.authorizationStatus == AuthorizationStatus.denied) {
        warning.value =
            'Notifiche disattivate. Abilitale nelle impostazioni di sistema di AuraChat.';
        return;
      }
      if (defaultTargetPlatform == TargetPlatform.iOS) {
        // FCM non può registrare l'installazione senza il token APNs. Il primo
        // token può arrivare qualche istante dopo il consenso.
        for (var attempt = 0; attempt < 40; attempt++) {
          if (await FirebaseMessaging.instance.getAPNSToken() != null) {
            break;
          }
          await Future<void>.delayed(const Duration(milliseconds: 500));
        }
        if (await FirebaseMessaging.instance.getAPNSToken() == null) {
          warning.value =
              'Registrazione Apple non disponibile. Riapri l’app e riprova; verifica Push Notifications e il profilo di firma iOS.';
          return;
        }
      }
      _registration = Completer<void>();
      final confirmed = _registration!.future.timeout(
        const Duration(seconds: 20),
      );
      // Attach the error handler before native registration can emit an event.
      final confirmation = confirmed.then<Object?>(
        (_) => null,
        onError: (Object e) => e,
      );
      await FirebaseMessaging.instance.register();
      if (_fid != null) {
        await _register(_fid!);
        if (!_registration!.isCompleted) _registration!.complete();
      }
      final failure = await confirmation;
      if (failure != null) throw failure;
      warning.value = null;
    } catch (error) {
      if (kDebugMode) {
        debugPrint('FCM registration failed: $error');
      }
      warning.value = 'Notifiche: ${friendlyError(error)}';
    } finally {
      _registration = null;
      _binding = false;
    }
  }

  Future<void> _register(String fid) async {
    final uid = _uid;
    if (uid == null || _installation == null) {
      return;
    }
    await FirebaseFirestore.instance
        .collection('users')
        .doc(uid)
        .collection('phones')
        .doc(_installation)
        .set({
          'fid': fid,
          'platform': defaultTargetPlatform == TargetPlatform.iOS
              ? 'ios'
              : 'android',
          'updated_at': DateTime.now().millisecondsSinceEpoch,
        }, SetOptions(merge: true));
  }

  Future<void> registerActivity(Map<String, String> activity) async {
    final uid = _uid, installation = _installation;
    if (uid == null || uid != activity['owner'] || installation == null) {
      throw StateError('Registrazione del telefono non pronta.');
    }
    await FirebaseFirestore.instance
        .collection('users')
        .doc(uid)
        .collection('phones')
        .doc(installation)
        .set({
          'live_activity': {
            'device': activity['device'],
            'chat': activity['chat'],
            'turn': activity['turn'],
            'token': activity['token'],
          },
        }, SetOptions(merge: true));
  }

  Future<void> signOut() async {
    final uid = _uid;
    if (uid != null && _installation != null) {
      await FirebaseFirestore.instance
          .collection('users')
          .doc(uid)
          .collection('phones')
          .doc(_installation)
          .delete();
    }
    await FirebaseMessaging.instance.unregister();
    await local.cancelAll();
    await removeConversationShortcuts();
    _uid = null;
    _fid = null;
    visibleConversation = null;
    visibleDevice = null;
    target.value = null;
    await FirebaseAuth.instance.signOut();
  }
}

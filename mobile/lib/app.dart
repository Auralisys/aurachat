import 'dart:async';
import 'dart:io';
import 'package:cloud_firestore/cloud_firestore.dart';
import 'package:file_picker/file_picker.dart';
import 'package:firebase_auth/firebase_auth.dart';
import 'package:firebase_core/firebase_core.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:image_picker/image_picker.dart';
import 'package:record/record.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:uuid/uuid.dart';
import 'attachment_views.dart';
import 'agent_avatar.dart';
import 'agent_sessions.dart';
import 'companion.dart';
import 'composer_attachments.dart';
import 'consent_card.dart';
import 'history_v3.dart';
import 'mentions.dart';
import 'markdown_table.dart';
import 'ui.dart';
import 'library_reveal.dart';
import 'turn_history.dart';
import 'turn_activity.dart';
import 'skill_picker.dart';
import 'message_queue.dart';
import 'queued_bubble.dart';
import 'skills_page.dart';
import 'dashboard_page.dart';
import 'chat_actions.dart';
import 'chat_recap.dart';
import 'chat_scroll.dart';
import 'library_drawer.dart';
import 'question_card.dart';
import 'message_images.dart';
import 'prompt_edit.dart';

final appPush = PushNotifications();
void startAuraChat() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const AuraChat());
}

class AuraChat extends StatefulWidget {
  const AuraChat({super.key});
  @override
  State<AuraChat> createState() => _AuraChatState();
}

class _AuraChatState extends State<AuraChat> with WidgetsBindingObserver {
  late Future<void> startup;
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    startup = initialize();
  }

  @override
  Future<bool> didPushRouteInformation(RouteInformation route) async {
    final target = NotificationTarget.fromActivityLink(route.uri);
    if (target == null) return false;
    appPush.open(target);
    return true;
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  Future<void> initialize() async {
    if (Firebase.apps.isEmpty) {
      // androidFirebaseOptions contiene l'app Android: su iOS è invalida e
      // Firebase termina il processo. Su iOS si usa GoogleService-Info.plist.
      if (defaultTargetPlatform == TargetPlatform.android) {
        await Firebase.initializeApp(options: androidFirebaseOptions);
      } else {
        await Firebase.initializeApp();
      }
    }
    FirebaseFirestore.instance.settings = const Settings(
      persistenceEnabled: false,
    );
    try {
      await appPush.initialize();
    } catch (error) {
      appPush.warning.value = 'Notifiche: ${friendlyError(error)}';
    }
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'AuraChat',
    debugShowCheckedModeBanner: false,
    theme: auraTheme(),
    home: FutureBuilder<void>(
      future: startup,
      builder: (context, snapshot) {
        if (snapshot.hasError) {
          return Scaffold(
            body: Center(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(friendlyError(snapshot.error!)),
                  RDButton.filled(
                    onPressed: () => setState(() => startup = initialize()),
                    child: const Text('Riprova'),
                  ),
                ],
              ),
            ),
          );
        }
        if (snapshot.connectionState != ConnectionState.done) {
          return const Scaffold(
            body: Center(child: CircularProgressIndicator()),
          );
        }
        return StreamBuilder<User?>(
          stream: FirebaseAuth.instance.authStateChanges(),
          builder: (context, auth) {
            if (auth.connectionState == ConnectionState.waiting) {
              return const Scaffold(
                body: Center(child: CircularProgressIndicator()),
              );
            }
            return auth.data == null
                ? const Login()
                : Workspace(key: ValueKey(auth.data!.uid), user: auth.data!);
          },
        );
      },
    ),
  );
}

class Login extends StatefulWidget {
  const Login({super.key});
  @override
  State<Login> createState() => _LoginState();
}

class _LoginState extends State<Login> {
  final email = TextEditingController(), password = TextEditingController();
  final form = GlobalKey<FormState>();
  bool busy = false, obscured = true;
  String? error;
  @override
  void dispose() {
    email.dispose();
    password.dispose();
    super.dispose();
  }

  Future<void> submit() async {
    if (busy || !form.currentState!.validate()) {
      return;
    }
    setState(() {
      busy = true;
      error = null;
    });
    try {
      await FirebaseAuth.instance.signInWithEmailAndPassword(
        email: email.text.trim(),
        password: password.text,
      );
    } catch (e) {
      if (mounted) {
        setState(() => error = friendlyError(e));
      }
    } finally {
      if (mounted) {
        setState(() => busy = false);
      }
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: Center(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(28),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: AutofillGroup(
              child: Form(
                key: form,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Align(
                      alignment: Alignment.centerLeft,
                      child: SvgPicture.asset(
                        'assets/logo.svg',
                        width: 48,
                        height: 48,
                      ),
                    ),
                    const SizedBox(height: 28),
                    Text(
                      'Il tuo desktop.\nOvunque sei.',
                      style: Theme.of(context).textTheme.headlineLarge
                          ?.copyWith(fontWeight: FontWeight.w600, height: 1.2),
                    ),
                    const SizedBox(height: 12),
                    const Text(
                      'Accedi con lo stesso account di AuraChat sul PC.',
                      style: TextStyle(color: muted, height: 1.5),
                    ),
                    const SizedBox(height: 32),
                    TextFormField(
                      controller: email,
                      enabled: !busy,
                      keyboardType: TextInputType.emailAddress,
                      autofillHints: const [AutofillHints.email],
                      textInputAction: TextInputAction.next,
                      decoration: const InputDecoration(labelText: 'Email'),
                      validator: (v) => v == null || !v.contains('@')
                          ? 'Inserisci la tua email'
                          : null,
                    ),
                    const SizedBox(height: 14),
                    TextFormField(
                      controller: password,
                      enabled: !busy,
                      obscureText: obscured,
                      autofillHints: const [AutofillHints.password],
                      onFieldSubmitted: (_) => submit(),
                      decoration: InputDecoration(
                        labelText: 'Password',
                        suffixIcon: RDButton.icon(
                          tooltip: obscured
                              ? 'Mostra password'
                              : 'Nascondi password',
                          style: IconButton.styleFrom(
                            foregroundColor: textColor,
                          ),
                          onPressed: () => setState(() => obscured = !obscured),
                          icon: Icon(
                            obscured
                                ? Icons.visibility_outlined
                                : Icons.visibility_off_outlined,
                          ),
                        ),
                      ),
                      validator: (v) => v == null || v.isEmpty
                          ? 'Inserisci la password'
                          : null,
                    ),
                    if (error != null)
                      Padding(
                        padding: const EdgeInsets.only(top: 16),
                        child: Text(
                          error!,
                          style: TextStyle(
                            color: Theme.of(context).colorScheme.error,
                          ),
                        ),
                      ),
                    const SizedBox(height: 24),
                    RDButton.filled(
                      onPressed: busy ? null : submit,
                      child: busy
                          ? const SizedBox(
                              width: 22,
                              height: 22,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            )
                          : const Text('Accedi'),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    ),
  );
}

class Workspace extends StatefulWidget {
  const Workspace({
    super.key,
    required this.user,
    this.companion,
    this.notifications,
  });
  final User user;
  final Companion? companion;
  final PushNotifications? notifications;
  @override
  State<Workspace> createState() => _WorkspaceState();
}

class _WorkspaceState extends State<Workspace> with WidgetsBindingObserver {
  late final Companion api;
  late final push = widget.notifications ?? appPush;
  // Session-only: queued drafts are not persisted across app restarts.
  final outbox = <(String, String), ConversationQueue>{};
  final queueSubscriptions = <StreamSubscription<dynamic>>[];
  ConversationQueue? get currentQueue => outbox[(deviceId, conversationId)];
  // Guidance already accepted by the PC, editable until the model reads it.
  final guides = <(String, String), PendingGuides>{};
  PendingGuides? get currentGuides => guides[(deviceId, conversationId)];
  (String, String)? guideEdit;
  final composer = TextEditingController();
  final composerFocus = FocusNode();
  // Draft attachments: they follow the composer text, not the conversation.
  late final attachments = ComposerAttachments(
    onError: (code) {
      if (mounted) setState(() => error = remoteError(code));
    },
  );
  final picker = ImagePicker();
  bool picking = false;
  // `@` mentions picked in the composer; the chips follow the `@Name` still in
  // the text, as in the prototype.
  final mentionPool = <ComposerMention>[];
  // Agents mentioned by the message being sent, for its pending bubble.
  List<String> pendingMentions = const [];
  // `project_paths` needs a conversation id even before a new chat exists.
  final mentionDraftId = const Uuid().v4();
  late final pathSearch = ProjectPathSearch((query, project) async {
    final device = deviceId;
    if (device == null) return const [];
    final result = await api.control(
      device,
      conversationId ?? mentionDraftId,
      'project_paths',
      {'query': query, 'project_id': project},
    );
    return [
      for (final file
          in ((result['files'] as List?) ?? const []).whereType<Map>())
        Map<String, dynamic>.from(file),
    ];
  });
  // Payloads of the message being sent, shown with the pending bubble.
  List<Map<String, dynamic>> pendingAttachments = const [];
  final libraryKey = GlobalKey<LibraryRevealState>();
  bool libraryExposed = false;
  String? readReceipt;
  final recorder = AudioRecorder();
  Stream<double>? micLevels;
  bool micActive = false, micTranscribing = false;
  String? micPath;
  Timer? micTimer;
  // True while a sidebar section, not a chat, fills the main content.
  bool libraryVisible = true;
  HomeSection section = HomeSection.dashboard;
  final dashboardCache = <String, DashboardSnapshot>{};
  final homeFolds = LibraryFolds();
  final drawerFolds = LibraryFolds(recentsOpen: false);
  bool changingPermission = false;
  final scroll = ChatScrollController();
  // Prompt the chat opened on, frozen when its messages first arrive.
  int? landingAnchor;
  // Earlier session of a Super agent's direct chat opened from its card.
  OpenSession? sessionOpen;
  double sessionReturnOffset = 0;
  bool closingSession = false;
  // Contexts of the session cards built last, to bring one back into view;
  // not GlobalKeys, which two lists crossfading in the switcher would share.
  final sessionCards = <int, BuildContext>{};
  late final StreamSubscription<QuerySnapshot<Map<String, dynamic>>>
  deviceSubscription,
  projectSubscription,
  conversationSubscription,
  agentSubscription;
  StreamSubscription<QuerySnapshot<Map<String, dynamic>>>? approvalSubscription,
      questionSubscription,
      liveSubscription;
  StreamSubscription<HistoryUpdate>? messageSubscription;
  StreamSubscription<DocumentSnapshot<Map<String, dynamic>>>?
  requestSubscription;
  final List<Map<String, dynamic>> devices = [];
  List<Map<String, dynamic>> chats = [],
      messages = [],
      approvals = [],
      questions = [];
  Map<String, Map<String, dynamic>> liveTurns = {};
  (String, String)? followedTurn;
  String? activityDevice;
  bool liveConfirmed = false;
  late final turnActivity = TurnActivity(
    widget.user.uid,
    push.registerActivity,
    (error) {
      if (mounted) {
        setState(
          () => this.error =
              'Live Activity non disponibile: ${friendlyError(error)}',
        );
      }
    },
  );

  void syncTurnActivity({bool force = false}) {
    if (!turnActivity.supported || !liveConfirmed) return;
    final visibleChat =
        canWatchFromPhone &&
            !libraryVisible &&
            (ModalRoute.isCurrentOf(context) ?? false) &&
            !libraryExposed
        ? conversationId
        : null;
    final previous = followedTurn;
    final followed = followedActivityTurn(
      previous: previous,
      openChat: visibleChat,
      live: liveTurns,
    );
    followedTurn = followed;
    if (followed == null) {
      if (previous != null) turnActivity.show(null);
      return;
    }
    final chat = followed.$1;
    final followedChat = chats.where((item) => item['id'] == chat).firstOrNull;
    final title = followedChat?['title'] as String?;
    final agentId = followedChat?['agent_id'];
    turnActivity.show(
      turnBadge(
        deviceId,
        chat,
        title,
        liveTurns[chat],
        avatarUrl: isDirectAgentChat(followedChat)
            ? AgentLook.of(agents[agentId]).imageUrl
            : null,
      ),
      force: force,
      allowStart: visibleChat == chat,
    );
  }

  // v3 index sources (contracts §4.7): never `companion/state`.
  Map<String, Map<String, dynamic>>? projectDocs, conversationDocs;
  Map<String, Map<String, dynamic>> agentDocs = {};
  ChatIndex index = const ChatIndex();
  String? deviceId,
      conversationId,
      projectId,
      chosenModel,
      requestConversation,
      activeRequestId,
      requestStatus,
      error,
      pendingText;
  bool loading = true, sending = false, loadingMessages = false;
  bool editHistoryReady = false, requestRestored = false;
  int? pendingEditIndex;
  bool notificationIndexReady = false, notificationDevicesReady = false;
  Timer? notificationWait;
  NotificationTarget? waitingNotification;
  int loadVersion = 0;
  Timer? clock;
  final watchSent = <String, int>{};
  bool get busy =>
      sending || requestStatus == 'pending' || requestStatus == 'running';
  Map<String, dynamic>? get activeLive =>
      liveTurnRunning(liveTurns[conversationId])
      ? liveTurns[conversationId]
      : null;
  bool get liveRunning => activeLive != null;
  bool get turnBusy => busy || liveRunning;
  bool get canCloseSession =>
      isDirectAgentChat(currentChat) &&
      online &&
      !loading &&
      !loadingMessages &&
      !turnBusy &&
      !closingSession &&
      sessionOpen == null &&
      messages.isNotEmpty &&
      !closesSession(messages.last) &&
      (currentQueue?.drafts.isEmpty ?? true) &&
      (currentGuides?.items.isEmpty ?? true);
  int? get chatUpdatedAt {
    final time = chats
        .where((c) => c['id'] == conversationId)
        .firstOrNull?['updated_at'];
    return time is int ? time : null;
  }

  bool get editContextReady =>
      !libraryVisible &&
      online &&
      editHistoryReady &&
      requestRestored &&
      chatUpdatedAt != null &&
      (device?['protocol'] as num? ?? 0) >= SavedPromptEdit.protocol &&
      requestStatus != 'pending' &&
      requestStatus != 'running' &&
      liveTurns[conversationId]?['status'] != 'running' &&
      !micActive &&
      !micTranscribing &&
      (currentGuides?.items.isEmpty ?? true) &&
      !outbox.values.any(
        (q) =>
            q.device == deviceId &&
            (q.drafts.isNotEmpty || q.operation != null),
      );

  /// Current step of the live turn, used instead of a generic loader.
  String? get livePhase {
    final turn = activeLive;
    if (turn == null) return null;
    final activity = (turn['activity'] as List? ?? [])
        .whereType<Map>()
        .toList();
    if (activity.isNotEmpty) {
      final last = activity.last;
      final title = _stepLabel(last);
      final command = _stepCommand(last);
      final path = (last['path'] ?? '').toString();
      final status = _stepStatus(last['status']);
      if (title.isNotEmpty) {
        return [
          title,
          if (command.isNotEmpty) command,
          if (path.isNotEmpty) path,
          if (status.isNotEmpty) status,
        ].join(' · ');
      }
    }
    final content = (turn['content'] as String? ?? '').trim();
    final reasoning = (turn['reasoning'] as String? ?? '').trim();
    if (content.isEmpty && reasoning.isNotEmpty) return 'Sto ragionando…';
    if (content.isNotEmpty) return 'Sto scrivendo…';
    return null;
  }

  Set<String> get workingChats => {
    for (final entry in liveTurns.entries)
      if (liveTurnRunning(entry.value)) entry.key,
  };
  Map<String, dynamic>? get device =>
      devices.where((d) => d['id'] == deviceId).firstOrNull;

  /// Reachable and on relay protocol 11+: older PCs are ignored (§4.7).
  bool get online =>
      device != null && deviceOnline(device!) && deviceSupported(device!);
  bool get canWatchFromPhone => push.foreground && online;
  bool get deviceOutdated => device != null && !deviceSupported(device!);
  Map<String, dynamic>? get currentChat =>
      chats.where((c) => c['id'] == conversationId).firstOrNull;
  Map<String, Map<String, dynamic>> get agents => index.agents;

  void rebuildIndex() {
    final projects = projectDocs, conversations = conversationDocs;
    if (projects == null || conversations == null) return;
    index = buildIndex(
      projects: projects,
      conversations: conversations,
      agents: agentDocs,
    );
    chats = index.chats;
    notificationIndexReady = true;
  }

  StreamSubscription<QuerySnapshot<Map<String, dynamic>>> listenIndex(
    Stream<QuerySnapshot<Map<String, dynamic>>> source,
    void Function(Map<String, Map<String, dynamic>> docs) store,
  ) => source.listen((snapshot) {
    if (!mounted) return;
    setState(() {
      store({for (final doc in snapshot.docs) doc.id: doc.data()});
      rebuildIndex();
    });
    openNotification();
  }, onError: fail);

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    composer.addListener(searchMentionPaths);
    push.foreground =
        WidgetsBinding.instance.lifecycleState == AppLifecycleState.resumed;
    composerFocus.addListener(() {
      if (composerFocus.hasFocus && libraryVisible) {
        setState(() => libraryVisible = false);
      }
    });
    api = widget.companion ?? Companion(widget.user.uid);
    turnActivity.bind();
    push.bind(widget.user.uid);
    push.target.addListener(openNotification);
    deviceSubscription = api.devices.snapshots().listen((snapshot) async {
      final prefs = await SharedPreferences.getInstance();
      if (!mounted) {
        return;
      }
      final previous = deviceId;
      setState(() {
        devices
          ..clear()
          ..addAll(
            snapshot.docs.map(
              (d) => <String, dynamic>{...d.data(), 'id': d.id},
            ),
          );
        devices.sort(
          (a, b) => ((b['last_seen'] as num?) ?? 0).compareTo(
            (a['last_seen'] as num?) ?? 0,
          ),
        );
        deviceId = busy && deviceId != null
            ? deviceId
            : preferredDevice(
                devices,
                deviceId ?? prefs.getString('device_${widget.user.uid}'),
              );
        if (!busy) {
          final replacement = onlineDeviceReplacement(devices, deviceId);
          if (devices.any(
            (d) => d['id'] == replacement && deviceSupported(d),
          )) {
            deviceId = replacement;
          }
        }
        push.visibleDevice = deviceId;
        loading = false;
        notificationDevicesReady = true;
      });
      if (previous != deviceId) {
        if (deviceId != null) {
          await prefs.setString('device_${widget.user.uid}', deviceId!);
        }
        watchApprovals();
        watchQuestions();
        watchLiveTurns();
        restoreRequest();
      }
      openNotification();
    }, onError: fail);
    projectSubscription = listenIndex(
      api.projects,
      (docs) => projectDocs = docs,
    );
    conversationSubscription = listenIndex(
      api.conversations,
      (docs) => conversationDocs = docs,
    );
    agentSubscription = listenIndex(api.agents, (docs) => agentDocs = docs);
    clock = Timer.periodic(const Duration(seconds: 10), (_) {
      if (mounted) {
        setState(() {});
        signalWatch();
        syncTurnActivity();
      }
    });
  }

  /// Tells the desktop what is open on the phone. A chat signal enables its
  /// completion pushes for 30 minutes; an agent chat's signal also follows
  /// its agent (`agent:{id}`); any signal makes the relay responsive.
  void signalWatch() {
    final target = deviceId;
    if (!canWatchFromPhone || target == null) return;
    final conversation = conversationId;
    final extra = conversation == null
        ? const {'notify': false}
        : watchExtra(currentChat);
    final key = '$target/${conversation ?? ''}/${extra['agent_id'] ?? ''}';
    final now = DateTime.now().millisecondsSinceEpoch;
    if (!watchDue(watchSent[key], now)) return;
    watchSent[key] = now;
    unawaited(
      api
          .send(
            target,
            conversation ?? const Uuid().v4(),
            '',
            action: 'watch',
            extra: extra,
          )
          .then<void>((_) {}, onError: (_) => watchSent.remove(key)),
    );
  }

  void acknowledgeVisibleAgent() {
    if (!mounted ||
        !canWatchFromPhone ||
        libraryVisible ||
        libraryExposed ||
        sessionOpen != null ||
        (busy &&
            requestConversation == conversationId &&
            pendingEditIndex != null) ||
        !editHistoryReady ||
        messages.isEmpty ||
        ModalRoute.of(context)?.isCurrent != true ||
        !isDirectAgentChat(currentChat)) {
      return;
    }
    final unread = agents[currentChat?['agent_id']]?['unread'];
    if (unread is! int || unread <= 0) {
      readReceipt = null;
      return;
    }
    final chat = conversationId!, target = deviceId!;
    final at = messages.last['created_at'];
    final key = '$target/$chat/${messages.length}/$at/$unread';
    if (readReceipt == key) return;
    readReceipt = key;
    unawaited(
      api
          .control(target, chat, 'agent_mark_read', {
            'message_count': messages.length,
            'last_at': at,
          })
          .then<void>(
            (_) {},
            onError: (Object e) {
              if (!mounted || readReceipt != key) return;
              debugPrint('Agent read receipt: $e');
              readReceipt = null;
            },
          ),
    );
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    turnActivity.dispose();
    push.visibleConversation = null;
    push.visibleDevice = null;
    notificationWait?.cancel();
    clock?.cancel();
    for (final subscription in queueSubscriptions) {
      subscription.cancel();
    }
    deviceSubscription.cancel();
    projectSubscription.cancel();
    conversationSubscription.cancel();
    agentSubscription.cancel();
    messageSubscription?.cancel();
    approvalSubscription?.cancel();
    questionSubscription?.cancel();
    liveSubscription?.cancel();
    requestSubscription?.cancel();
    push.target.removeListener(openNotification);
    micTimer?.cancel();
    if (micActive) recorder.cancel();
    unawaited(recorder.dispose());
    final recording = micPath;
    if (recording != null) {
      final file = File(recording);
      unawaited(
        file.exists().then((exists) async {
          if (exists) await file.delete();
        }),
      );
    }
    composerFocus.dispose();
    composer.dispose();
    pathSearch.dispose();
    attachments.dispose();
    scroll.dispose();
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    push.foreground = state == AppLifecycleState.resumed;
    if (push.foreground) {
      push.bind(widget.user.uid);
      signalWatch();
      syncTurnActivity(force: true);
      WidgetsBinding.instance.addPostFrameCallback(
        (_) => acknowledgeVisibleAgent(),
      );
      WidgetsBinding.instance.ensureVisualUpdate();
    }
  }

  void fail(Object e) {
    if (mounted) {
      setState(() {
        error = friendlyError(e);
        loading = false;
        loadingMessages = false;
      });
    }
  }

  void openNotification() {
    final target = push.target.value;
    if (target == null || !mounted) {
      notificationWait?.cancel();
      notificationWait = null;
      waitingNotification = null;
      return;
    }
    if (waitingNotification != target) {
      notificationWait?.cancel();
      notificationWait = null;
      waitingNotification = target;
    }
    if (target.uid != widget.user.uid) {
      push.target.value = null;
      push.warning.value =
          'Questa notifica appartiene a un altro account. Accedi con l’account che l’ha ricevuta.';
      return;
    }
    final chat = chats.where((c) => c['id'] == target.conversation).firstOrNull;
    if (!notificationIndexReady || !notificationDevicesReady || chat == null) {
      // A completion may reach FCM before the desktop publishes the updated index.
      notificationWait ??= Timer(const Duration(seconds: 20), () {
        if (!mounted || push.target.value != target) return;
        push.target.value = null;
        push.warning.value =
            'La chat della notifica non è disponibile. Controlla la connessione o riaprila dall’elenco chat.';
      });
      return;
    }
    if (target.device.isNotEmpty &&
        !devices.any((device) => device['id'] == target.device)) {
      push.target.value = null;
      push.warning.value =
          'Il PC della notifica non è più disponibile per questo account.';
      return;
    }
    push.target.value = null;
    Navigator.of(context).popUntil((route) => route.isFirst);
    libraryKey.currentState?.close();
    composerFocus.unfocus();
    if (target.device.isNotEmpty && target.device != deviceId) {
      unawaited(
        selectDevice(target.device, fromNotification: true).catchError(fail),
      );
    }
    selectChat(chat);
  }

  void watchApprovals() {
    approvalSubscription?.cancel();
    if (deviceId == null) {
      return;
    }
    approvalSubscription = api.devices
        .doc(deviceId)
        .collection('approvals')
        .snapshots()
        .listen((snapshot) {
          if (mounted) {
            setState(
              () => approvals = snapshot.docs
                  .map((d) => d.data())
                  .where(
                    (a) =>
                        (a['status'] == 'waiting' ||
                            a['status'] == 'pending') &&
                        DateTime.now().millisecondsSinceEpoch -
                                ((a['created_at'] as num?)?.toInt() ?? 0) <
                            600000,
                  )
                  .toList(),
            );
          }
        }, onError: fail);
  }

  void watchQuestions() {
    questionSubscription?.cancel();
    if (deviceId == null) {
      return;
    }
    questionSubscription = api.questions(deviceId!).listen((snapshot) {
      if (mounted) {
        setState(
          () => questions = snapshot.docs
              .map((d) => d.data())
              .where(
                (q) =>
                    q['status'] == 'pending' &&
                    DateTime.now().millisecondsSinceEpoch -
                            ((q['created_at'] as num?)?.toInt() ?? 0) <
                        600000,
              )
              .toList(),
        );
      }
    }, onError: fail);
  }

  void watchLiveTurns() {
    liveSubscription?.cancel();
    if (activityDevice != null && activityDevice != deviceId) {
      turnActivity.show(null, force: true);
      followedTurn = null;
    }
    activityDevice = deviceId;
    liveConfirmed = false;
    if (deviceId == null) {
      liveTurns = {};
      return;
    }
    final watchedDevice = deviceId!;
    liveTurns = {};
    for (final lane in outbox.values.where((q) => q.device == watchedDevice)) {
      lane.liveKnown = false;
    }
    liveSubscription = api.liveTurns(watchedDevice).listen((snapshot) {
      if (!mounted || deviceId != watchedDevice) return;
      setState(() {
        liveConfirmed = !snapshot.metadata.isFromCache;
        liveTurns = {for (final doc in snapshot.docs) doc.id: doc.data()};
        for (final lane in outbox.values.where(
          (q) => q.device == watchedDevice,
        )) {
          lane.observeLive(liveTurns[lane.conversation]);
        }
        syncGuides(watchedDevice);
      });
      syncTurnActivity();
      flushQueues();
      if (liveRunning &&
          snapshot.docChanges.any((c) => c.doc.id == conversationId)) {
        scroll.followAfterLayout(within: 120);
      }
    }, onError: fail);
  }

  void syncGuides(String device) {
    for (final MapEntry(key: conversation, value: live) in liveTurns.entries) {
      if ((live['guidance'] as List?)?.isNotEmpty ?? false) {
        guides.putIfAbsent((device, conversation), PendingGuides.new);
      }
    }
    for (final MapEntry(key: key, value: tracker) in guides.entries) {
      if (key.$1 == device) tracker.sync(liveTurns[key.$2]);
    }
    guides.removeWhere((key, tracker) => key.$1 == device && !tracker.running);
  }

  Future<void> restoreRequest() async {
    final target = deviceId;
    requestRestored = false;
    final prefs = await SharedPreferences.getInstance();
    final saved = prefs.getString('request_${widget.user.uid}');
    if (!mounted || target != deviceId) return;
    final parts = saved?.split('/');
    if (parts != null && parts.length == 2 && parts.first == deviceId) {
      watchRequest(parts.last);
    } else {
      setState(() => requestRestored = true);
    }
  }

  void watchRequest(String id) {
    requestSubscription?.cancel();
    activeRequestId = id;
    final watchedDevice = deviceId!;
    requestSubscription = api
        .requests(watchedDevice)
        .doc(id)
        .snapshots(includeMetadataChanges: true)
        .listen((snapshot) {
          if (!mounted || deviceId != watchedDevice || activeRequestId != id) {
            return;
          }
          if (snapshot.data() == null) {
            setState(() => requestRestored = !snapshot.metadata.isFromCache);
            return;
          }
          final data = snapshot.data()!;
          setState(() {
            requestRestored = !snapshot.metadata.isFromCache;
            final previous = requestStatus;
            requestStatus = data['status'];
            requestConversation = data['conversation_id'];
            pendingText = busy ? data['content'] : null;
            final index = data['edit_index'];
            pendingEditIndex = busy && index is int && index >= 0
                ? index
                : null;
            if (!busy) pendingAttachments = const [];
            for (final lane in outbox.values.where(
              (q) => q.device == watchedDevice,
            )) {
              lane.observeRequest(id, data['status'] as String?);
            }
            if (requestStatus == 'failed' && previous != 'failed') {
              error = remoteError(data['error'] as String?);
            }
          });
          flushQueues();
        }, onError: fail);
  }

  Future<void> selectDevice(String id, {bool fromNotification = false}) async {
    if (busy && !fromNotification) {
      return;
    }
    setState(() {
      deviceId = id;
      push.visibleDevice = id;
      requestStatus = null;
      activeRequestId = null;
      pendingEditIndex = null;
      requestRestored = false;
      pendingText = null;
      pendingAttachments = const [];
    });
    requestSubscription?.cancel();
    watchApprovals();
    watchQuestions();
    watchLiveTurns();
    restoreRequest();
    signalWatch();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('device_${widget.user.uid}', id);
  }

  void scrollToBottom() {
    final version = loadVersion;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || version != loadVersion || scroll.positions.length != 1) {
        return;
      }
      final target = scroll.position.maxScrollExtent;
      if (MediaQuery.disableAnimationsOf(context)) {
        scroll.jumpTo(target);
        scroll.followAfterLayout(within: 100);
      } else {
        scroll.animateTo(
          target,
          duration: const Duration(milliseconds: 200),
          curve: Curves.easeOut,
        );
      }
    });
  }

  /// Shows only [session], from its start, under a pinned bar.
  void openSession(AgentSession session) {
    final id = conversationId;
    if (id == null) return;
    sessionReturnOffset = scroll.positions.length == 1 ? scroll.offset : 0;
    setState(
      () => sessionOpen = (
        conversation: id,
        start: session.start,
        users: ownMessages(messages),
      ),
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && scroll.positions.length == 1) scroll.jumpTo(0);
    });
  }

  /// Back to the whole chat, with the card of the session just read in view.
  void backToChat() {
    final start = sessionOpen?.start;
    setState(() => sessionOpen = null);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || scroll.positions.length != 1) return;
      // Rebuild near the card, even when years of cards precede it.
      scroll.jumpTo(sessionReturnOffset);
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final card = sessionCards[start];
        if (mounted && card != null && card.mounted) scroll.reveal(card);
      });
      WidgetsBinding.instance.ensureVisualUpdate();
    });
  }

  void selectChat(Map<String, dynamic>? chat) {
    push.target.value = null;
    if (micActive) {
      micTimer?.cancel();
      micActive = false;
      micPath = null;
      unawaited(recorder.cancel().catchError(fail));
    }
    push.visibleConversation = chat?['id'] as String?;
    push.visibleDevice = deviceId;
    final version = ++loadVersion;
    messageSubscription?.cancel();
    setState(() {
      libraryVisible = false;
      conversationId = chat?['id'];
      projectId = chat?['project_id'];
      messages = [];
      editHistoryReady = false;
      landingAnchor = null;
      sessionOpen = null;
      sessionCards.clear();
      loadingMessages = chat != null;
      error = null;
    });
    syncTurnActivity();
    signalWatch();
    if (chat == null) {
      return;
    }
    messageSubscription = api
        .history(conversationId!)
        .listen(
          (update) {
            if (!mounted || version != loadVersion) return;
            final decoded = update.messages;
            if (update.waiting == 'deleted') {
              openSection(section);
              setState(() => error = 'Questa chat è stata eliminata sul PC.');
              return;
            }
            if (decoded == null) {
              // Reader rules: keep what is shown until a complete version;
              // a chat before its first complete push shows as empty.
              setState(() {
                editHistoryReady = false;
                if (update.waiting == 'missing' ||
                    update.waiting == 'not_ready') {
                  loadingMessages = false;
                }
              });
              return;
            }
            final wasLoading = loadingMessages;
            // A chat at rest opens on its last exchange; one with a turn running,
            // waiting or queued opens at the bottom, where it is moving.
            final atRest =
                !(busy && requestConversation == conversationId) &&
                !liveRunning &&
                (currentQueue?.drafts.isEmpty ?? true) &&
                (currentGuides?.items.isEmpty ?? true);
            // A new prompt or rewritten history can invalidate the open session.
            final leaveSession =
                sessionOpen != null &&
                openedSession(
                      sessionOpen,
                      agentSessions(decoded),
                      conversationId,
                      decoded,
                    ) ==
                    null;
            setState(() {
              messages = decoded;
              if (leaveSession) sessionOpen = null;
              editHistoryReady =
                  update.confirmed &&
                  decoded.indexed.every(
                    (entry) => entry.$2['sequence'] == entry.$1,
                  );
              loadingMessages = false;
              if (wasLoading) {
                landingAnchor = atRest ? lastPromptIndex(decoded) : null;
              }
            });
            // The list lands by itself when it is built; later snapshots only
            // follow the bottom if the user is already there.
            if (leaveSession) {
              scrollToBottom();
            } else if (!wasLoading) {
              scroll.followAfterLayout(within: 100);
            }
          },
          onError: (Object e) {
            if (!mounted || version != loadVersion) return;
            editHistoryReady = false;
            fail(e);
          },
        );
  }

  Future<void> editPrompt(int index, Map<String, dynamic> original) async {
    if (sending ||
        !editContextReady ||
        !SavedPromptEdit.answered(messages, index) ||
        !identical(messages[index], original)) {
      return;
    }
    final prompt = SavedPromptEdit(messages, index, chatUpdatedAt!);
    final target = deviceId, chat = conversationId;
    final problem =
        prompt.hasAttachments && device!['protocol'] < attachmentProtocol
        ? 'Aggiorna AuraChat sul PC per modificare messaggi con allegati.'
        : prompt.attachmentProblem;
    if (problem != null) {
      setState(() => error = problem);
      return;
    }
    bool current() =>
        mounted &&
        editContextReady &&
        deviceId == target &&
        conversationId == chat &&
        identical(messages, prompt.history) &&
        chatUpdatedAt == prompt.updatedAt;
    final replacement = await showDialog<String>(
      context: context,
      builder: (_) => EditPromptDialog(prompt: prompt),
    );
    if (!mounted || replacement == null) return;
    if (sending || !current() || !prompt.accepts(replacement)) {
      setState(() => error = EditUnavailable.message);
      return;
    }
    // A positional edit never enters the append/steer queue or the composer.
    await submitChat(replacement, edit: (prompt: prompt, current: current));
  }

  Future<void> send() async {
    if (pendingEditIndex != null && busy) return;
    // Sending never ends a dictation: ✓ puts the transcript in the draft.
    if (micActive) return;
    final text = composer.text.trim();
    if ((text.isEmpty && attachments.isEmpty) || !online) {
      return;
    }
    final notReady = attachments.preparing > 0
        ? 'Attendi che le immagini siano pronte.'
        : attachments.problem != null
        ? remoteError(attachments.problem)
        : attachments.isNotEmpty &&
              ((device?['protocol'] as num?)?.toInt() ?? 0) < attachmentProtocol
        ? 'Aggiorna AuraChat sul PC per inviare allegati dal telefono.'
        : null;
    if (notReady != null) {
      setState(() => error = notReady);
      return;
    }
    if (turnBusy || (currentQueue?.drafts.isNotEmpty ?? false)) {
      final target = conversationId;
      if (target == null) return;
      final asGuide =
          guideEdit == (deviceId, target) && liveTurnRunning(liveTurns[target]);
      guideEdit = null;
      late final ConversationQueue lane;
      final mention = buildMentionDraft(text, mentionPool);
      final draft = QueuedDraft(
        const Uuid().v4(),
        mention.content,
        attachments.take(),
        mention.agentIds,
        mention.paths,
      );
      setState(() {
        lane = outbox.putIfAbsent((
          deviceId!,
          target,
        ), () => ConversationQueue(deviceId!, target, projectId));
        if (lane.drafts.isEmpty && lane.operation == null) {
          lane.completed = false;
          lane.paused = null;
          lane.waitingRequest = busy ? activeRequestId : null;
          lane.waitingTurn = null;
          lane.observeLive(liveTurns[target]);
          // A failed request cannot authorize a later automatic retry.
          if (requestStatus == 'failed') {
            lane.paused = 'Controlla la chat prima di inviare la coda.';
          }
        }
        lane.drafts.add(draft);
        sessionOpen = null;
        composer.clear();
        mentionPool.clear();
      });
      scrollToBottom();
      flushQueues();
      // An edited guide goes back as guidance, like on desktop.
      if (asGuide) await sendQueuedNow(lane, draft);
      return;
    }
    guideEdit = null;
    final mention = buildMentionDraft(text, mentionPool);
    await submitChat(
      mention.content,
      typed: text,
      mentions: mention.agentIds,
      mentionExtra: mentionPayload(
        mention.content,
        agentIds: mention.agentIds,
        paths: mention.paths,
      ),
    );
  }

  /// Updates the `project_paths` lookup for the `@` being typed.
  void searchMentionPaths() {
    final query = online && deviceId != null
        ? atQuery(composer.text, composer.selection.baseOffset)
        : null;
    pathSearch.update(query, projectId);
  }

  /// Picks a row of the `@` list: the `@query` becomes `@Name `.
  void pickMention(ComposerMention mention) {
    final active = activeMentions(composer.text, mentionPool);
    if (mention.agent &&
        !active.contains(mention) &&
        active.where((m) => m.agent).length >= maxAgentMentions) {
      setState(() => error = 'Puoi menzionare al massimo 6 Super agents.');
      return;
    }
    mentionPool
      ..remove(mention)
      ..add(mention);
    insertMention(composer, mention);
    composerFocus.requestFocus();
  }

  /// Opens a direct or project chat from a Super agent card.
  void openAgentChat(String id) {
    final known = chats.where((c) => c['id'] == id).firstOrNull;
    if (known == null && !id.endsWith('-direct')) {
      setState(
        () => error = englishSessions(context)
            ? 'This chat is no longer available.'
            : 'Questa chat non è più disponibile.',
      );
      return;
    }
    selectChat(known ?? {'id': id, 'project_id': null});
  }

  Future<void> submitChat(
    String text, {
    ({SavedPromptEdit prompt, bool Function() current})? edit,
    String? typed,
    List<String> mentions = const [],
    Map<String, dynamic> mentionExtra = const {},
  }) async {
    final isNew = conversationId == null;
    final id = conversationId ?? const Uuid().v4();
    final targetDevice = deviceId!;
    final targetProject = projectId;
    final files = edit == null ? attachments.take() : <ComposerAttachment>[];
    final payloads =
        edit?.prompt.attachments ?? [for (final file in files) file.payload];
    setState(() {
      sending = true;
      // The previous, already terminal receipt must not overwrite this edit
      // while its transaction is being checked.
      if (edit != null) activeRequestId = null;
      error = null;
      pendingText = text;
      pendingMentions = mentions;
      pendingEditIndex = edit?.prompt.index;
      pendingAttachments = payloads;
      requestConversation = id;
      sessionOpen = null;
    });
    scrollToBottom();
    var sent = false;
    try {
      final request = await api.send(
        targetDevice,
        id,
        text,
        newConversation: isNew,
        project: targetProject,
        extra: {
          if (isNew && chosenModel != null) 'model': chosenModel,
          if (edit == null) ...mentionExtra,
        },
        attachments: payloads,
        edit: edit,
      );
      sent = true;
      if (!mounted) {
        return;
      }
      if (edit == null && composer.text.trim() == (typed ?? text)) {
        composer.clear();
        mentionPool.clear();
      }
      for (final lane in outbox.values.where(
        (q) =>
            q.device == targetDevice &&
            q.waitingRequest == null &&
            !q.completed,
      )) {
        lane.waitingRequest = request;
      }
      if (isNew && conversationId == null && deviceId == targetDevice) {
        selectChat({'id': id, 'project_id': targetProject});
      }
      if (deviceId == targetDevice) {
        setState(() => requestStatus = 'pending');
        watchRequest(request);
      }
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString(
        'request_${widget.user.uid}',
        '$targetDevice/$request',
      );
    } catch (e) {
      // Like the text, attachments that never reached the PC stay in the draft.
      if (!sent && mounted) {
        if (edit == null) attachments.restore(files);
        pendingEditIndex = null;
        pendingAttachments = const [];
      }
      fail(e);
    } finally {
      if (mounted) {
        setState(() => sending = false);
        flushQueues();
      }
    }
  }

  void flushQueues() {
    if (!mounted || busy || !online) return;
    for (final lane in outbox.values) {
      if (lane.device != deviceId || !lane.canFlush) continue;
      if (liveTurnRunning(liveTurns[lane.conversation])) continue;
      dispatchQueued(lane, lane.drafts.first);
      return;
    }
  }

  Future<void> dispatchQueued(
    ConversationQueue lane,
    QueuedDraft draft, {
    bool guide = false,
  }) async {
    if (!mounted || lane.device != deviceId || !online) return;
    if (guide &&
        (!liveTurnRunning(liveTurns[lane.conversation]) ||
            busy && requestConversation != lane.conversation)) {
      return;
    }
    if (!guide && busy) return;
    if (!lane.begin(draft, asGuide: guide)) return;
    setState(() {
      if (!guide) sending = true;
    });
    try {
      final payloads = [for (final file in draft.attachments) file.payload];
      final request = await api.send(
        lane.device,
        lane.conversation,
        draft.text,
        project: lane.project,
        action: guide ? 'steer' : 'chat',
        attachments: payloads,
        extra: mentionPayload(
          draft.text,
          agentIds: draft.agentIds,
          paths: draft.paths,
          withMentions: !guide,
        ),
      );
      if (!mounted) return;
      if (!guide) {
        lane.waitingRequest = request;
        requestConversation = lane.conversation;
        pendingText = draft.text;
        pendingMentions = draft.agentIds;
        pendingAttachments = payloads;
        requestStatus = 'pending';
        activeRequestId = request;
        final prefs = await SharedPreferences.getInstance();
        await prefs.setString(
          'request_${widget.user.uid}',
          '${lane.device}/$request',
        );
      }
      // Keep watching late terminal receipts even if the user changes chat/device.
      late final StreamSubscription<DocumentSnapshot<Map<String, dynamic>>>
      receipt;
      receipt = api
          .requests(lane.device)
          .doc(request)
          .snapshots()
          .listen(
            (snapshot) {
              if (!mounted) return;
              final status = snapshot.data()?['status'] as String?;
              if (!['completed', 'failed', 'cancelled'].contains(status)) {
                return;
              }
              setState(() {
                if (guide) {
                  lane.finishGuide(draft, accepted: status == 'completed');
                  final result = snapshot.data()?['result'];
                  if (status == 'completed' &&
                      result is Map &&
                      result['id'] is String &&
                      lane.device == deviceId) {
                    guides.putIfAbsent((
                        lane.device,
                        lane.conversation,
                      ), PendingGuides.new)
                      ..sync(liveTurns[lane.conversation])
                      ..accepted(
                        result['id'] as String,
                        draft.text,
                        draft.attachments,
                      );
                  }
                } else {
                  lane.observeRequest(request, status);
                  if (activeRequestId == request) {
                    requestStatus = status;
                    pendingText = null;
                    pendingAttachments = const [];
                  }
                }
                if (status != 'completed') {
                  error = remoteError(snapshot.data()?['error'] as String?);
                }
              });
              receipt.cancel();
              queueSubscriptions.remove(receipt);
              flushQueues();
            },
            onError: (Object e) {
              // Unknown outcome: retain the draft, unlock the queue and require
              // an explicit resume; never replay automatically.
              if (mounted) {
                setState(() {
                  lane.operation = null;
                  lane.steering = false;
                  lane.paused =
                      'Esito da verificare sul PC. Il messaggio non verrà reinviato.';
                });
              }
            },
          );
      queueSubscriptions.add(receipt);
    } catch (e) {
      if (mounted) {
        setState(() {
          lane.operation = null;
          lane.steering = false;
          lane.paused =
              'Esito da verificare sul PC. Il messaggio non verrà reinviato.';
          error = friendlyError(e);
        });
      }
    } finally {
      if (mounted && !guide) setState(() => sending = false);
    }
  }

  /// Removes the draft from the queue and returns it to the composer for
  /// editing, like reopening your own queued message.
  void editQueued(ConversationQueue lane, QueuedDraft draft) {
    if (lane.operation != null || !lane.remove(draft)) return;
    final base = composer.text.trimRight();
    final merged = base.isEmpty ? draft.text : '$base\n${draft.text}';
    attachments.restore(draft.attachments);
    for (final id in draft.agentIds) {
      final name = agents[id]?['name'];
      if (name is String && name.isNotEmpty) {
        final mention = ComposerMention.agent(id, name);
        mentionPool
          ..remove(mention)
          ..add(mention);
      }
    }
    setState(() {
      composer.value = TextEditingValue(
        text: merged,
        selection: TextSelection.collapsed(offset: merged.length),
      );
    });
    composerFocus.requestFocus();
  }

  /// Takes back guidance the model has not read yet. Editing returns the text
  /// to the composer; the next send while the turn runs is a guide again.
  Future<void> withdrawGuide(
    PendingGuides tracker,
    PendingGuide guide, {
    bool edit = false,
  }) async {
    final device = deviceId, conversation = conversationId;
    if (device == null ||
        conversation == null ||
        guide.withdrawing ||
        !online) {
      return;
    }
    setState(() => guide.withdrawing = true);
    try {
      final result = await api.control(
        device,
        conversation,
        'withdraw_guidance',
        {'guidance_id': guide.id},
      );
      if (!mounted) return;
      final content = result['content'];
      final text = content is String && content.trim().isNotEmpty
          ? content.trim()
          : guide.text;
      setState(() {
        tracker.withdrawn(guide);
        if (edit) {
          final base = composer.text.trimRight();
          final merged = base.isEmpty ? text : '$base\n$text';
          composer.value = TextEditingValue(
            text: merged,
            selection: TextSelection.collapsed(offset: merged.length),
          );
          attachments.restore(guide.attachments);
          guideEdit = (device, conversation);
        }
      });
      if (edit) composerFocus.requestFocus();
    } catch (e) {
      if (!mounted) return;
      final read =
          e is StateError &&
          ['guidance_consumed', 'chat_not_running'].contains(e.message);
      setState(() {
        guide.withdrawing = false;
        if (read) tracker.items.remove(guide);
        error = read ? 'Il modello ha già letto la guida.' : friendlyError(e);
      });
    }
  }

  /// Sends this draft now: as guidance while its turn is running, otherwise
  /// immediately (ahead of the rest of the queue).
  Future<void> sendQueuedNow(ConversationQueue lane, QueuedDraft draft) async {
    if (!mounted ||
        lane.operation != null ||
        !online ||
        lane.device != deviceId) {
      return;
    }
    if (liveTurnRunning(liveTurns[lane.conversation])) {
      if (!draft.canGuide) {
        setState(() => lane.promote(draft));
        return;
      }
      await dispatchQueued(lane, draft, guide: true);
      return;
    }
    if (busy) {
      setState(
        () => error =
            'Attendi che il turno corrente termini, poi riprova a inviare subito.',
      );
      return;
    }
    if (!lane.drafts.remove(draft)) return;
    lane.drafts.insert(0, draft);
    lane.paused = null;
    lane.completed = true;
    await dispatchQueued(lane, draft);
  }

  Future<void> resumeQueue(ConversationQueue lane) async {
    if (lane.operation != null || lane.running || busy || !online) return;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Inviare la coda?'),
        content: const Text(
          'Controlla sul PC che questi messaggi non siano già stati elaborati. Verranno inviati in ordine.',
        ),
        actions: [
          RDButton.text(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Annulla'),
          ),
          RDButton.text(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Invia'),
          ),
        ],
      ),
    );
    if (!mounted ||
        confirmed != true ||
        lane.operation != null ||
        lane.running) {
      return;
    }
    setState(() {
      lane.paused = null;
      lane.completed = true;
    });
    flushQueues();
  }

  Future<void> action(
    String action, {
    Map<String, dynamic> extra = const {},
  }) async {
    final id = action == 'stop'
        ? conversationId ?? requestConversation
        : action == 'permission'
        ? conversationId ?? const Uuid().v4()
        : conversationId;
    if (deviceId == null || id == null) {
      return;
    }
    try {
      if (action == 'stop' &&
          requestStatus == 'pending' &&
          activeRequestId != null) {
        final ref = api.requests(deviceId!).doc(activeRequestId);
        Object? parts;
        final cancelled = await api.db.runTransaction<bool>((
          transaction,
        ) async {
          final snapshot = await transaction.get(ref);
          if (snapshot.data()?['status'] != 'pending') {
            return false;
          }
          parts = snapshot.data()?['attachment_parts'];
          transaction.update(ref, {
            'status': 'cancelled',
            'finished_at': DateTime.now().millisecondsSinceEpoch,
          });
          return true;
        });
        if (cancelled) {
          // The PC will never read the attachments of a cancelled request.
          api.discardParts(deviceId!, parts);
          return;
        }
      }
      final request = await api.send(
        deviceId!,
        id,
        '',
        action: action,
        extra: extra,
      );
      final result = await api
          .requests(deviceId!)
          .doc(request)
          .snapshots()
          .firstWhere(
            (s) => ['completed', 'failed'].contains(s.data()?['status']),
          )
          .timeout(const Duration(seconds: 30));
      if (result.data()?['status'] == 'failed' && mounted) {
        setState(() => error = remoteError(result.data()?['error']));
      }
    } catch (e) {
      fail(e);
    }
  }

  Future<void> answerQuestion(
    Map<String, dynamic> question,
    Map<String, dynamic> answer,
  ) async {
    final id = conversationId;
    if (deviceId == null || id == null) {
      throw StateError('Seleziona un PC disponibile.');
    }
    try {
      await api.control(deviceId!, id, 'answer_question', {
        'question_id': question['id'],
        'answer': answer,
      });
    } on StateError catch (e) {
      throw StateError(remoteError(e.message));
    }
  }

  Future<void> chooseDevice() => showModalBottomSheet<void>(
    context: context,
    showDragHandle: true,
    builder: (context) => SafeArea(
      child: ListView(
        shrinkWrap: true,
        children: [
          const Padding(
            padding: EdgeInsets.all(24),
            child: Text(
              'Collegati a un PC',
              style: TextStyle(fontSize: 22, fontWeight: FontWeight.w600),
            ),
          ),
          if (devices.isEmpty)
            const Padding(
              padding: EdgeInsets.all(24),
              child: Text('Apri AuraChat sul PC e accedi con questo account.'),
            ),
          ...devices.map(
            (d) => RDTile(
              leading: const Icon(Icons.computer_outlined),
              title: Text(d['name'] ?? 'Computer'),
              subtitle: Text(
                !deviceSupported(d)
                    ? 'Aggiorna AuraChat sul PC'
                    : deviceOnline(d)
                    ? 'Disponibile'
                    : 'Non raggiungibile',
              ),
              trailing: d['id'] == deviceId
                  ? const Icon(Icons.check, color: orchid)
                  : null,
              onTap: busy || !deviceSupported(d)
                  ? null
                  : () {
                      selectDevice(d['id']);
                      Navigator.pop(context);
                    },
            ),
          ),
        ],
      ),
    ),
  );

  /// Swaps the main content in place, like the desktop sidebar.
  void openSection(HomeSection next) {
    composerFocus.unfocus();
    selectChat(null);
    setState(() {
      libraryVisible = true;
      section = next;
    });
  }

  void openLibrary() => openSection(HomeSection.library);

  void newChat([String? project]) {
    selectChat(null);
    setState(() => projectId = project);
    composerFocus.requestFocus();
  }

  Widget sectionView() {
    if (section == HomeSection.library) return library();
    final dashboard = section == HomeSection.dashboard;
    final what = dashboard ? 'vedere la Dashboard' : 'gestire le skill';
    final target = deviceId;
    final pc = device;
    final blocked = target == null || pc == null
        ? 'Collega un PC per $what.'
        : deviceProtocol(pc) < (dashboard ? dashboardProtocol : 4)
        ? 'Aggiorna AuraChat sul PC per $what.'
        : !online
        ? pc['remote_enabled'] == false
              ? 'Abilita il collegamento remoto sul PC per $what.'
              : 'Apri AuraChat sul PC per $what.'
        : null;
    if (blocked != null) {
      return Center(
        key: ValueKey('off-$section'),
        child: Padding(
          padding: const EdgeInsets.all(32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                dashboard
                    ? 'Dashboard non disponibile'
                    : 'Skill non disponibili',
                textAlign: TextAlign.center,
                style: const TextStyle(
                  fontSize: 22,
                  fontWeight: FontWeight.w600,
                  letterSpacing: -.4,
                ),
              ),
              const SizedBox(height: 10),
              Text(
                blocked,
                textAlign: TextAlign.center,
                style: const TextStyle(color: muted, fontSize: 14, height: 1.5),
              ),
              const SizedBox(height: 20),
              RDButton.outlined(
                onPressed: openLibrary,
                child: const Text('Apri Chat e progetti'),
              ),
            ],
          ),
        ),
      );
    }
    final pcName = pc!['name']?.toString() ?? 'PC selezionato';
    if (!dashboard) {
      return SkillsPage(
        key: ValueKey('skills-$target'),
        pcName: pcName,
        projects: projects,
        initialProject: projectId,
        request: (action, arguments) =>
            api.control(target!, const Uuid().v4(), action, arguments),
      );
    }
    return DashboardPage(
      key: ValueKey('dashboard-$target'),
      pcName: pcName,
      index: () => index,
      working: workingChats,
      cached: dashboardCache[target],
      onLoaded: (snapshot) => dashboardCache[target!] = snapshot,
      onOpen: openAgentChat,
      request: () =>
          api.control(target!, const Uuid().v4(), 'dashboard', const {}),
    );
  }

  Future<void> chatAction(ChatAction action) async {
    final chat = chats.where((c) => c['id'] == conversationId).firstOrNull;
    if (chat == null) return;
    final id = chat['id'] as String;
    if (action == ChatAction.recap) {
      final target = deviceId;
      composerFocus.unfocus();
      await Navigator.of(context).push<void>(
        MaterialPageRoute(
          builder: (_) => ChatRecapPage(
            title: chat['title']?.toString() ?? 'Chat',
            conversationId: id,
            pcName: device?['name']?.toString() ?? 'Nessun PC selezionato',
            messages: List.of(messages),
            online: online,
            protocol: (device?['protocol'] as num? ?? 0).toInt(),
            hasProject: chat['project_id'] != null,
            liveTurn: activeLive,
            anyRunning: workingChats.isNotEmpty || busy,
            messagesStream: api
                .history(id)
                .map((update) => update.messages)
                .where((messages) => messages != null)
                .cast<List<Map<String, dynamic>>>(),
            liveStream: target == null
                ? null
                : api
                      .liveTurns(target)
                      .map(
                        (snapshot) => snapshot.docs
                            .map(
                              (doc) => {
                                ...doc.data(),
                                'conversation_id': doc.id,
                              },
                            )
                            .toList(),
                      ),
            deviceStream: target == null
                ? null
                : api.devices
                      .doc(target)
                      .snapshots()
                      .map((snapshot) => snapshot.data() ?? {}),
            request: (action, arguments) {
              if (target == null) {
                throw StateError('Seleziona un PC disponibile.');
              }
              return api.control(target, id, action, arguments);
            },
          ),
        ),
      );
      return;
    }
    if (action == ChatAction.copy) {
      await Clipboard.setData(
        ClipboardData(
          text: messages
              .map(
                (m) =>
                    '${m['role'] == 'user' ? 'Tu' : 'AuraChat'}:\n${m['content'] ?? ''}',
              )
              .join('\n\n'),
        ),
      );
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('Conversazione copiata')));
      }
      return;
    }
    if (action == ChatAction.closeSession) {
      final target = deviceId;
      if (target == null || !canCloseSession) return;
      final last = messages.last;
      setState(() => closingSession = true);
      try {
        await api.control(target, id, 'close_session', const {});
        // Never attach a delayed receipt to a newer message or chat.
        if (mounted &&
            conversationId == id &&
            identical(messages.lastOrNull, last) &&
            !closesSession(last)) {
          setState(
            () => messages = [
              ...messages.take(messages.length - 1),
              {
                ...last,
                'activity': [
                  ...(last['activity'] as List? ?? const []),
                  {
                    'kind': 'session',
                    'action': 'close',
                    'at': DateTime.now().millisecondsSinceEpoch,
                  },
                ],
              },
            ],
          );
        }
      } on StateError catch (e) {
        final code = RegExp(r'^[a-z_]+$').hasMatch(e.message);
        if (mounted) {
          setState(() => error = code ? remoteError(e.message) : e.message);
        }
      } catch (e) {
        if (mounted) setState(() => error = e.toString());
      } finally {
        if (mounted) setState(() => closingSession = false);
      }
      return;
    }
    final target = deviceId;
    if (target == null ||
        !online ||
        workingChats.contains(id) ||
        (currentQueue?.drafts.isNotEmpty ?? false)) {
      return;
    }
    if (((device?['protocol'] as num?)?.toInt() ?? 0) < 4) {
      setState(
        () => error = 'Aggiorna AuraChat sul PC per modificare la chat.',
      );
      return;
    }
    final extra = <String, dynamic>{
      'expected_updated_at': chat['updated_at'],
      'expected_title': chat['title'],
    };
    if (action == ChatAction.rename) {
      final title = await showDialog<String>(
        context: context,
        builder: (_) => RenameChatDialog(title: chat['title'].toString()),
      );
      if (!mounted || title == null || title == chat['title']) return;
      extra['title'] = title;
    } else {
      final confirmed = await showDialog<bool>(
        context: context,
        builder: (context) => AlertDialog(
          title: const Text('Eliminare questa chat?'),
          content: Text(
            '“${chat['title']}” verrà eliminata dalla cronologia sincronizzata, anche sul PC. L’operazione non è annullabile.',
          ),
          actions: [
            RDButton.text(
              onPressed: () => Navigator.pop(context, false),
              child: const Text('Annulla'),
            ),
            RDButton.filled(
              onPressed: () => Navigator.pop(context, true),
              child: const Text('Elimina chat'),
            ),
          ],
        ),
      );
      if (!mounted || confirmed != true) return;
      extra['confirm_delete'] = true;
    }
    try {
      await api.control(
        target,
        id,
        action == ChatAction.rename ? 'rename_chat' : 'delete_chat',
        extra,
      );
      if (mounted && conversationId == id && action == ChatAction.delete) {
        openSection(section);
      }
    } catch (e) {
      if (mounted) setState(() => error = e.toString());
    }
  }

  Map<String, dynamic> get projects => index.projects;

  String? get permissionMode =>
      (device?['project_permissions'] as Map?)?[projectId] as String?;
  String get permissionLabel => switch (permissionMode) {
    'ask' => 'Richiedi approvazione',
    'auto' => 'Approva per me',
    'full' => 'Accesso completo',
    _ => 'Permessi progetto',
  };
  String? get selectedModelId {
    final chat = chats.where((c) => c['id'] == conversationId).firstOrNull;
    return chat?['model'] as String? ??
        chosenModel ??
        device?['active_model'] as String?;
  }

  String get modelName {
    final id = selectedModelId;
    return ((device?['models'] as List?) ?? [])
                .where((m) => m['id'] == id)
                .firstOrNull?['name']
            as String? ??
        'Scegli modello';
  }

  List<ComposerChoice> get modelChoices => ((device?['models'] as List?) ?? [])
      .whereType<Map>()
      .map(
        (m) => ComposerChoice(
          value: m['id'] as String,
          label: (m['name'] ?? m['id']).toString(),
        ),
      )
      .toList();

  String? get projectName => projects[projectId]?['name']?.toString();

  List<Map<String, dynamic>> get availableSkills {
    Map? catalog;
    if (projectId == null) {
      catalog = device?['global_skills'] as Map?;
    } else {
      final catalogs = device?['project_skills'] as Map?;
      catalog = catalogs?[projectId] as Map?;
    }
    return ((catalog?['skills'] as List?) ?? [])
        .whereType<Map>()
        .map((s) => Map<String, dynamic>.from(s))
        .toList();
  }

  List<ComposerChoice> get permissionChoices => [
    if (projectId == null)
      const ComposerChoice(
        value: 'project',
        label: 'Scegli progetto',
        description:
            'I permessi di file e comandi si gestiscono nelle chat di progetto.',
      ),
    if (projectId != null && permissionMode == null)
      const ComposerChoice(
        value: 'unsupported',
        label: 'Collega un desktop aggiornato',
        description:
            'Serve AuraChat aggiornato sul PC per modificare i permessi.',
        enabled: false,
      ),
    ComposerChoice(
      value: 'ask',
      label: 'Richiedi approvazione',
      description: 'Chiede conferma prima di scrivere file o eseguire comandi.',
      enabled: permissionMode != null && !changingPermission,
    ),
    ComposerChoice(
      value: 'auto',
      label: 'Approva per me',
      description:
          'Revisiona automaticamente i comandi e chiede conferma per azioni rischiose o incerte.',
      enabled: permissionMode != null && !changingPermission,
    ),
    ComposerChoice(
      value: 'full',
      label: 'Accesso completo',
      description: 'File e comandi senza conferme, anche fuori dal progetto.',
      enabled: permissionMode != null && !changingPermission,
    ),
  ];

  void selectModel(String id) {
    setState(() => chosenModel = id);
    if (conversationId != null) {
      action('model', extra: {'model': id});
    }
  }

  Future<void> applyPermission(String mode) async {
    final project = projectId;
    if (mode == 'project') {
      await chooseProject();
      return;
    }
    if (permissionMode == null || mode == permissionMode) return;
    var confirmed = false;
    if (mode == 'full') {
      confirmed =
          await showDialog<bool>(
            context: context,
            builder: (context) => AlertDialog(
              title: const Text('Consentire accesso completo?'),
              content: Text(
                'Per ${projects[project]?['name'] ?? 'questo progetto'}, AuraChat potrà modificare file ed eseguire comandi senza conferme, anche fuori dal progetto, con accesso alla rete e i permessi del tuo account di sistema.',
              ),
              actions: [
                RDButton.text(
                  onPressed: () => Navigator.pop(context, false),
                  child: const Text('Annulla'),
                ),
                RDButton.filled(
                  onPressed: () => Navigator.pop(context, true),
                  child: const Text('Consenti accesso completo'),
                ),
              ],
            ),
          ) ??
          false;
      if (!confirmed || !mounted) return;
    }
    setState(() => changingPermission = true);
    await action(
      'permission',
      extra: {
        'project_id': project,
        'mode': mode,
        'confirm_full_access': confirmed,
      },
    );
    if (mounted) setState(() => changingPermission = false);
  }

  static const speechLanguages = {
    'ar',
    'de',
    'el',
    'en',
    'es',
    'fr',
    'it',
    'ja',
    'ko',
    'nl',
    'pl',
    'pt',
    'vi',
    'zh',
  };

  String get dictationLanguage {
    final code = WidgetsBinding.instance.platformDispatcher.locale.languageCode
        .toLowerCase();
    return speechLanguages.contains(code) ? code : 'en';
  }

  String dictationError(Object failure) {
    final code = failure is DictationException
        ? failure.code
        : failure.toString();
    if (code.contains('speech_model_missing')) {
      return 'Scarica prima il modello vocale da AuraChat sul PC (Impostazioni › Voce).';
    }
    if (code.contains('speech_busy') || code.contains('speech_loading')) {
      return 'Il modello vocale sul PC è occupato. Riprova tra poco.';
    }
    if (code.contains('speech_silence')) {
      return 'Non ho sentito nulla. Riprova parlando più vicino al microfono.';
    }
    if (code.contains('speech_invalid_audio') ||
        code.contains('invalid_audio') ||
        code.contains('audio_missing')) {
      return 'L’audio registrato non è valido. Riprova.';
    }
    if (code.contains('audio_too_large')) {
      return 'La dettatura è troppo lunga. Registra un messaggio più breve.';
    }
    if (code.contains('speech_language')) {
      return 'La lingua del telefono non è supportata dal modello vocale del PC.';
    }
    if (code.contains('TimeoutException')) {
      return 'La trascrizione sta impiegando troppo tempo. Riprova tra poco.';
    }
    return 'Trascrizione non riuscita. Controlla che il PC sia collegato.';
  }

  Future<void> toggleMic() async {
    if (micTranscribing) return;
    if (micActive) {
      await finishDictation();
      return;
    }
    if (!online) return;
    final speech = device?['speech'];
    if (speech is! Map) {
      setState(
        () => error = 'Aggiorna AuraChat sul PC per dettare dal telefono.',
      );
      return;
    }
    if (speech['ready'] != true) {
      setState(
        () => error =
            'Scarica prima il modello vocale da AuraChat sul PC (Impostazioni › Voce).',
      );
      return;
    }
    if (speech['busy'] == true || speech['loading'] == true) {
      setState(
        () => error = 'Il modello vocale sul PC è occupato. Riprova tra poco.',
      );
      return;
    }
    try {
      if (!await recorder.hasPermission()) {
        if (mounted) {
          setState(
            () => error =
                'Consenti l’accesso al microfono nelle impostazioni di sistema.',
          );
        }
        return;
      }
      final path =
          '${Directory.systemTemp.path}/aurachat-dictation-${DateTime.now().millisecondsSinceEpoch}.wav';
      await recorder.start(
        const RecordConfig(
          encoder: AudioEncoder.wav,
          sampleRate: 16000,
          numChannels: 1,
          echoCancel: true,
          noiseSuppress: true,
        ),
        path: path,
      );
      micPath = path;
      micLevels = recorder
          .onAmplitudeChanged(const Duration(milliseconds: 80))
          .map((sample) => sample.current)
          .handleError(fail);
      micTimer?.cancel();
      // The desktop model accepts up to two minutes; keep the upload small.
      micTimer = Timer(const Duration(seconds: 60), () {
        if (micActive) unawaited(finishDictation());
      });
      if (mounted) setState(() => micActive = true);
    } catch (_) {
      if (mounted) {
        setState(() => error = 'Impossibile avviare la registrazione.');
      }
    }
  }

  /// X while dictating: the recording is discarded, never uploaded or sent.
  void cancelDictation() {
    if (!micActive || micTranscribing) return;
    micTimer?.cancel();
    micPath = null;
    unawaited(recorder.cancel().catchError(fail));
    setState(() => micActive = false);
  }

  /// ✓ while dictating: the transcript joins the draft without sending.
  Future<void> finishDictation() async {
    if (!micActive || micTranscribing) return;
    final version = loadVersion;
    final target = deviceId;
    final targetConversation = conversationId ?? const Uuid().v4();
    micTimer?.cancel();
    setState(() {
      micActive = false;
      micTranscribing = true;
    });
    final path = micPath;
    micPath = null;
    try {
      final stopped = await recorder.stop();
      final file = File(stopped ?? path ?? '');
      if (!await file.exists()) throw DictationException('audio_missing');
      final audio = await file.readAsBytes();
      try {
        await file.delete();
      } catch (_) {}
      if (audio.length <= 44) throw DictationException('speech_silence');
      if (target == null) throw DictationException('device_missing');
      final text = await api.transcribe(
        target,
        targetConversation,
        audio,
        dictationLanguage,
      );
      if (!mounted || version != loadVersion) return;
      setState(() => micTranscribing = false);
      final base = composer.text.trimRight();
      final merged = base.isEmpty ? text : '$base $text';
      composer.value = TextEditingValue(
        text: merged,
        selection: TextSelection.collapsed(offset: merged.length),
      );
      composerFocus.requestFocus();
    } catch (failure) {
      if (mounted && version == loadVersion) {
        setState(() => error = dictationError(failure));
      }
    } finally {
      if (mounted && micTranscribing) {
        setState(() => micTranscribing = false);
      }
    }
  }

  Widget library() => ChatLibrary(
    key: const PageStorageKey('library-home'),
    folds: homeFolds,
    projects: projects,
    chats: chats,
    agents: agents,
    selectedId: conversationId,
    working: workingChats,
    onSelect: (chat) {
      composerFocus.unfocus();
      selectChat(chat);
    },
    onNew: newChat,
  );

  Future<void> searchChats() {
    return Navigator.of(context).push<void>(
      MaterialPageRoute(
        fullscreenDialog: true,
        builder: (route) => LibrarySearch(
          results: (query, scope) => ChatLibrary(
            projects: projects,
            chats: chats,
            agents: agents,
            query: query,
            scope: scope,
            working: workingChats,
            onSelect: (chat) {
              Navigator.pop(route);
              if (mounted) selectChat(chat);
            },
            onNew: (project) {
              Navigator.pop(route);
              if (mounted) newChat(project);
            },
          ),
        ),
      ),
    );
  }

  Future<void> chooseProject() => showModalBottomSheet<void>(
    context: context,
    showDragHandle: true,
    builder: (sheetContext) => SafeArea(
      child: ListView(
        shrinkWrap: true,
        children: [
          const Padding(
            padding: EdgeInsets.fromLTRB(24, 8, 24, 16),
            child: Text(
              'Progetto',
              style: TextStyle(fontSize: 20, fontWeight: FontWeight.w600),
            ),
          ),
          RDTile(
            leading: const Icon(Icons.chat_bubble_outline_rounded),
            title: const Text('Chat libera'),
            trailing: projectId == null
                ? const Icon(Icons.check_rounded, color: orchid)
                : null,
            onTap: () {
              setState(() => projectId = null);
              Navigator.pop(sheetContext);
            },
          ),
          ...projects.entries.map(
            (p) => RDTile(
              leading: const Icon(Icons.folder_outlined),
              title: Text(p.value['name'] ?? 'Progetto'),
              trailing: projectId == p.key
                  ? const Icon(Icons.check_rounded, color: orchid)
                  : null,
              onTap: () {
                setState(() => projectId = p.key);
                Navigator.pop(sheetContext);
              },
            ),
          ),
        ],
      ),
    ),
  );

  Widget composerOptions({BuildContext? sheet}) {
    void close() {
      if (sheet != null) Navigator.pop(sheet);
    }

    return ComposerTopChips(
      isNew: conversationId == null,
      projectLabel: projectName ?? 'Chat libera',
      deviceOnline: online,
      onProject: () {
        close();
        chooseContext();
      },
      permissionMode: permissionMode,
      permissionLabel: permissionLabel,
      permissions: permissionChoices,
      onPermissionSelected: (mode) {
        close();
        applyPermission(mode);
      },
      locked: turnBusy,
      onLocked: () => ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          const SnackBar(
            content: Text(
              'Non puoi cambiare i permessi mentre l’agente lavora.',
            ),
          ),
        ),
      modelName: modelName,
      models: modelChoices,
      selectedModel: selectedModelId,
      onModelSelected: (id) {
        close();
        selectModel(id);
      },
      modelEnabled: online && !turnBusy,
    );
  }

  /// The composer "+" keeps writing options reachable with a hardware keyboard too.
  Future<void> attachFiles() async {
    if (picking) return;
    picking = true;
    try {
      final pick = await showAttachmentSheet(
        context,
        imageRoom: attachments.imageRoom,
        mention: true,
        controls: MediaQuery.viewInsetsOf(context).bottom == 0
            ? (sheet) => composerOptions(sheet: sheet)
            : null,
      );
      if (pick == null || !mounted) return;
      if (pick == AttachmentPick.mention) {
        startMention(composer);
        composerFocus.requestFocus();
        return;
      }
      final List<AttachmentSource> sources;
      if (pick == AttachmentPick.files) {
        final files = await FilePicker.pickFiles();
        sources = [
          for (final file in files)
            AttachmentSource(
              file.name,
              file.readAsBytes,
              size: await file.length(),
            ),
        ];
      } else {
        // `limit` must be positive; the sheet already disables photos at 0.
        final room = attachments.imageRoom;
        if (room <= 0) return;
        final images = pick == AttachmentPick.camera
            ? [
                ?await picker.pickImage(
                  source: ImageSource.camera,
                  requestFullMetadata: false,
                ),
              ]
            : await picker.pickMultiImage(
                limit: room,
                requestFullMetadata: false,
              );
        sources = [
          for (final image in images)
            AttachmentSource(
              image.name,
              image.readAsBytes,
              size: await image.length(),
              image: true,
            ),
        ];
      }
      if (sources.isEmpty || !mounted) return;
      setState(() => error = null);
      unawaited(attachments.add(sources));
    } on PlatformException catch (e) {
      if (mounted) {
        setState(
          () => error = switch (e.code) {
            'camera_access_denied' =>
              'Consenti l’accesso alla fotocamera nelle impostazioni di sistema.',
            'photo_access_denied' =>
              'Consenti l’accesso alle foto nelle impostazioni di sistema.',
            'no_available_camera' => 'Nessuna fotocamera disponibile.',
            _ => 'Impossibile aprire la selezione dei file.',
          },
        );
      }
    } catch (_) {
      if (mounted) {
        setState(() => error = 'Impossibile aprire la selezione dei file.');
      }
    } finally {
      picking = false;
    }
  }

  /// Header label of a new chat: PC and project, both chosen before the first
  /// message. Existing chats belong to their project, so only the PC changes.
  Future<void> chooseContext() async {
    if (libraryVisible || conversationId != null) return chooseDevice();
    await showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      builder: (sheetContext) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            RDTile(
              leading: const Icon(Icons.laptop_mac_outlined),
              title: const Text('Scegli PC'),
              subtitle: Text(device?['name'] ?? 'Nessun PC selezionato'),
              enabled: !busy,
              onTap: () {
                Navigator.pop(sheetContext);
                chooseDevice();
              },
            ),
            RDTile(
              leading: const Icon(Icons.folder_outlined),
              title: const Text('Scegli progetto'),
              subtitle: Text(projects[projectId]?['name'] ?? 'Chat libera'),
              enabled: !busy,
              onTap: () {
                Navigator.pop(sheetContext);
                chooseProject();
              },
            ),
            const SizedBox(height: 12),
          ],
        ),
      ),
    );
  }

  Widget notice(String message, String action, VoidCallback onTap) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
    child: Row(
      children: [
        const Icon(Icons.info_outline_rounded, size: 18, color: muted),
        const SizedBox(width: 10),
        Expanded(
          child: Text(
            message,
            style: const TextStyle(color: muted, fontSize: 13),
          ),
        ),
        RDButton.text(onPressed: onTap, child: Text(action)),
      ],
    ),
  );

  @override
  Widget build(BuildContext context) {
    final activeChat = chats
        .where((c) => c['id'] == conversationId)
        .firstOrNull;
    if (isDirectAgentChat(activeChat)) {
      WidgetsBinding.instance.addPostFrameCallback(
        (_) => acknowledgeVisibleAgent(),
      );
    }
    final activeRequest = busy && requestConversation == conversationId;
    final visibleMessages = activeRequest && pendingEditIndex != null
        ? messages.take(pendingEditIndex!.clamp(0, messages.length))
        : messages;
    final canEdit = !sending && editContextReady;
    final activeLiveTurn = activeLive;
    // A Super agent's direct chat shows one session at a time: the earlier
    // ones fold into cards that scroll with it, a card opens only its own.
    final sessions = !libraryVisible && isDirectAgentChat(activeChat)
        ? agentSessions(
            visibleMessages.toList(),
            since: (activeLiveTurn?['started_at'] as num?)?.toInt() ?? 0,
            english: englishSessions(context),
          )
        : const <AgentSession>[];
    final openedView = openedSession(
      sessionOpen,
      sessions,
      conversationId,
      messages,
    );
    final shownSession = openedView ?? sessions.lastOrNull;
    final projectChats = isDirectAgentChat(activeChat) && openedView == null
        ? chats
              .where(
                (c) =>
                    c['origin'] == 'agent' &&
                    c['agent_id'] == activeChat?['agent_id'],
              )
              .toList()
        : const <Map<String, dynamic>>[];
    final linked = projectChats.isEmpty
        ? const <Object?>{}
        : {
            for (final m in messages)
              for (final e
                  in (m['activity'] as List? ?? const []).whereType<Map>())
                if (e['card'] is Map &&
                    e['card']['type'] == 'agent_project_chat')
                  e['card']['conversation_id'],
          };
    final sessionCardsShown = openedView == null && sessions.isNotEmpty
        ? sessions.sublist(0, sessions.length - 1)
        : const <AgentSession>[];
    final anchor = landingAnchor;
    final messageAnchor = shownSession == null
        ? anchor
        : anchor != null &&
              anchor >= shownSession.start &&
              anchor < shownSession.end
        ? sessionCardsShown.length + anchor - shownSession.start
        : null;
    final reduceMotion = MediaQuery.disableAnimationsOf(context);
    final keyboard = MediaQuery.viewInsetsOf(context).bottom > 0;
    final floatComposer =
        !libraryVisible &&
        !keyboard &&
        messages.isNotEmpty &&
        !approvals.any((a) => a['conversation_id'] == conversationId) &&
        !questions.any((q) => q['conversation_id'] == conversationId) &&
        !MediaQuery.highContrastOf(context) &&
        !MediaQuery.accessibleNavigationOf(context);
    // Messages scroll under the header too; only the push warning can sit
    // above the list then, so it alone needs the header inset.
    final floatHeader = floatComposer && online && error == null && !loading;
    return PopScope(
      // Back: chat → its section, section → Dashboard, Dashboard → exit.
      canPop:
          libraryVisible && section == HomeSection.dashboard && !libraryExposed,
      onPopInvokedWithResult: (didPop, result) {
        if (didPop) return;
        if (libraryExposed) {
          libraryKey.currentState?.close();
        } else {
          openSection(libraryVisible ? HomeSection.dashboard : section);
        }
      },
      child: LibraryReveal(
        key: libraryKey,
        onChanged: (open) {
          setState(() => libraryExposed = open);
          syncTurnActivity();
        },
        library: LibraryDrawer(
          onClose: () => libraryKey.currentState?.close(),
          index: index,
          folds: drawerFolds,
          email: widget.user.email ?? '',
          selectedId: conversationId,
          working: workingChats,
          section: libraryVisible ? section : null,
          onLibrary: openLibrary,
          onSearch: searchChats,
          onSkills: () => openSection(HomeSection.skills),
          onDashboard: () => openSection(HomeSection.dashboard),
          onSelect: (chat) {
            composerFocus.unfocus();
            selectChat(chat);
          },
          onNew: busy ? null : newChat,
          onSignOut: () async {
            try {
              await push.signOut();
            } catch (e) {
              fail(e);
            }
          },
        ),
        child: Scaffold(
          extendBody: floatComposer,
          extendBodyBehindAppBar: floatHeader,
          appBar: AppBar(
            backgroundColor: floatHeader ? Colors.transparent : null,
            toolbarHeight: 64,
            bottom: openedView == null
                ? null
                : SessionBar(session: openedView, onBack: backToChat),
            centerTitle: libraryVisible,
            leadingWidth: 72,
            leading: Padding(
              padding: const EdgeInsets.only(left: 12, top: 8, bottom: 8),
              child: RoundButton(
                icon: Icons.menu_rounded,
                label: 'Apri menu',
                onPressed: () => libraryKey.currentState?.open(),
              ),
            ),
            // The bar has a fixed height, so two lines clamp very large text.
            title: MediaQuery.withClampedTextScaling(
              maxScaleFactor: 1.4,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: libraryVisible
                    ? CrossAxisAlignment.center
                    : CrossAxisAlignment.start,
                children: [
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (!libraryVisible && isDirectAgentChat(activeChat)) ...[
                        AgentAvatar(
                          AgentLook.of(agents[activeChat?['agent_id']]),
                          size: 24,
                        ),
                        const SizedBox(width: 8),
                      ],
                      Flexible(
                        child: Text(
                          libraryVisible
                              ? switch (section) {
                                  HomeSection.dashboard => 'Dashboard',
                                  HomeSection.library => 'Chat e progetti',
                                  HomeSection.skills => 'Skill',
                                }
                              : activeChat?['title'] ?? 'Nuova chat',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: libraryVisible ? 20 : 17,
                            height: 1.25,
                            fontWeight: FontWeight.w600,
                            color: textColor,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Flexible(
                        child: ChatContextLabel(
                          project: libraryVisible ? null : projectName,
                          pc: device?['name']?.toString(),
                          online: online,
                          tooltip: !libraryVisible && conversationId == null
                              ? 'Cambia PC o progetto'
                              : 'Cambia PC',
                          onTap: busy ? null : chooseContext,
                        ),
                      ),
                      if (shownSession != null) ...[
                        const SizedBox(width: 4),
                        SessionUsageLabel(session: shownSession),
                      ],
                    ],
                  ),
                ],
              ),
            ),
            actions: [
              if (libraryVisible && section != HomeSection.skills)
                Padding(
                  padding: const EdgeInsets.only(right: 16),
                  child: RoundButton(
                    icon: Icons.search_rounded,
                    label: 'Cerca chat',
                    onPressed: searchChats,
                  ),
                ),
              if (!libraryVisible && activeChat != null)
                Padding(
                  padding: const EdgeInsets.only(right: 16),
                  child: ChatActionsMenu(
                    title: activeChat['title'] as String?,
                    onNew: busy ? null : () => newChat(projectId),
                    canModify:
                        online &&
                        !workingChats.contains(conversationId) &&
                        !(currentQueue?.drafts.isNotEmpty ?? false),
                    canCopy: messages.isNotEmpty,
                    canCloseSession: canCloseSession,
                    onSelected: chatAction,
                  ),
                ),
            ],
          ),
          body: SafeArea(
            top: false,
            bottom: !floatComposer,
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 760),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    ValueListenableBuilder<String?>(
                      valueListenable: push.warning,
                      builder: (context, warning, _) => warning == null
                          ? const SizedBox.shrink()
                          : Padding(
                              padding: EdgeInsets.only(
                                top: floatHeader
                                    ? MediaQuery.paddingOf(context).top
                                    : 0,
                              ),
                              child: notice(
                                warning,
                                'Riprova',
                                () => push.bind(widget.user.uid),
                              ),
                            ),
                    ),
                    if (!online && !loading)
                      notice(
                        deviceOutdated
                            ? outdatedPcMessage
                            : device?['remote_enabled'] == false
                            ? 'Collegamento remoto da abilitare sul PC.'
                            : 'Apri AuraChat sul PC per inviare messaggi.',
                        'Scegli PC',
                        chooseDevice,
                      ),
                    if (error != null)
                      notice(
                        error!,
                        'Chiudi',
                        () => setState(() => error = null),
                      ),
                    Expanded(
                      child: ValueListenableBuilder<String?>(
                        valueListenable: push.warning,
                        builder: (context, warning, child) =>
                            MediaQuery.removePadding(
                              context: context,
                              removeTop: warning != null,
                              child: child!,
                            ),
                        child: AnimatedSwitcher(
                          duration: reduceMotion
                              ? Duration.zero
                              : const Duration(milliseconds: 180),
                          switchInCurve: Curves.easeOutCubic,
                          child: loading || loadingMessages
                              ? const Center(
                                  child: CircularProgressIndicator(
                                    strokeWidth: 2,
                                  ),
                                )
                              : libraryVisible
                              ? sectionView()
                              : messages.isEmpty &&
                                    projectChats.isEmpty &&
                                    !activeRequest &&
                                    activeLiveTurn == null &&
                                    (currentQueue?.drafts.isEmpty ?? true) &&
                                    (currentGuides?.items.isEmpty ?? true)
                              ? const Center(
                                  child: Padding(
                                    padding: EdgeInsets.all(32),
                                    child: Column(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        Text(
                                          'Da dove iniziamo?',
                                          textAlign: TextAlign.center,
                                          style: TextStyle(
                                            fontSize: 24,
                                            fontWeight: FontWeight.w600,
                                            letterSpacing: -.5,
                                          ),
                                        ),
                                        SizedBox(height: 10),
                                        Text(
                                          'Scrivi un messaggio per iniziare.',
                                          textAlign: TextAlign.center,
                                          style: TextStyle(
                                            color: muted,
                                            fontSize: 14,
                                            height: 1.5,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                )
                              : ConversationList(
                                  key: const ValueKey('conversation-messages'),
                                  controller: scroll,
                                  anchorIndex: messageAnchor,
                                  children: [
                                    for (final (i, session)
                                        in sessionCardsShown.indexed)
                                      Builder(
                                        key: ValueKey(
                                          'session-${session.start}',
                                        ),
                                        builder: (context) {
                                          sessionCards[session.start] = context;
                                          return Padding(
                                            padding: EdgeInsets.only(
                                              bottom:
                                                  i ==
                                                      sessionCardsShown.length -
                                                          1
                                                  ? 20
                                                  : 8,
                                            ),
                                            child: SessionCard(
                                              session: session,
                                              onOpen: () =>
                                                  openSession(session),
                                            ),
                                          );
                                        },
                                      ),
                                    for (final (index, message)
                                        in visibleMessages.indexed)
                                      if (shownSession == null ||
                                          (index >= shownSession.start &&
                                              index < shownSession.end))
                                        MessageView(
                                          key: shownSession == null
                                              ? null
                                              : ValueKey('message-$index'),
                                          message: message,
                                          agents: agents,
                                          onOpenAgentChat: openAgentChat,
                                          byline: AgentByline.of(
                                            message,
                                            chat: currentChat,
                                            agents: agents,
                                          ),
                                          onEdit:
                                              canEdit &&
                                                  SavedPromptEdit.answered(
                                                    messages,
                                                    index,
                                                  )
                                              ? () => editPrompt(index, message)
                                              : null,
                                        ),
                                    for (final chat in projectChats.where(
                                      (c) => !linked.contains(c['id']),
                                    ))
                                      InlineCard(
                                        key: ValueKey(
                                          'project-chat-${chat['id']}',
                                        ),
                                        event: {
                                          'card': {
                                            'type': 'agent_project_chat',
                                            'conversation_id': chat['id'],
                                            'title': chat['title'],
                                          },
                                        },
                                        onOpenChat: openAgentChat,
                                      ),
                                    if (openedView == null &&
                                        activeRequest &&
                                        pendingText != null &&
                                        (pendingText!.isNotEmpty ||
                                            pendingAttachments.isNotEmpty) &&
                                        (pendingEditIndex != null ||
                                            !messages.any(
                                              (m) =>
                                                  m['role'] == 'user' &&
                                                  m['content'] == pendingText &&
                                                  m == messages.last,
                                            )))
                                      MessageView(
                                        agents: agents,
                                        message: {
                                          'role': 'user',
                                          'content': pendingText,
                                          'attachments': pendingAttachments,
                                          'mentions': [
                                            for (final id in pendingMentions)
                                              {'kind': 'agent', 'agent_id': id},
                                          ],
                                        },
                                      ),
                                    if (openedView == null)
                                      if (liveUserBubble(
                                            activeLiveTurn,
                                            messages,
                                            requested: activeRequest,
                                            pending: pendingText,
                                          )
                                          case final bubble?)
                                        MessageView(
                                          message: bubble,
                                          agents: agents,
                                        ),
                                    if (openedView == null &&
                                        activeLiveTurn != null)
                                      ...((activeLiveTurn['segments']
                                                  as List?) ??
                                              const [])
                                          .whereType<Map>()
                                          .map(
                                            (segment) => MessageView(
                                              message:
                                                  Map<String, dynamic>.from(
                                                    segment,
                                                  ),
                                              live: true,
                                              agents: agents,
                                              onOpenAgentChat: openAgentChat,
                                            ),
                                          ),
                                    if (openedView == null &&
                                        activeLiveTurn != null &&
                                        ((activeLiveTurn['content']
                                                        as String? ??
                                                    '')
                                                .trim()
                                                .isNotEmpty ||
                                            (activeLiveTurn['reasoning']
                                                        as String? ??
                                                    '')
                                                .trim()
                                                .isNotEmpty ||
                                            ((activeLiveTurn['activity']
                                                        as List?) ??
                                                    [])
                                                .isNotEmpty))
                                      MessageView(
                                        live: true,
                                        agents: agents,
                                        onOpenAgentChat: openAgentChat,
                                        byline: AgentByline.of(
                                          const {'role': 'assistant'},
                                          chat: currentChat,
                                          agents: agents,
                                        ),
                                        onStopAgent: (id) => action(
                                          'stop_agent',
                                          extra: {'agent_id': id},
                                        ),
                                        onStopShell: (id) => action(
                                          'stop_shell',
                                          extra: {'shell_id': id},
                                        ),
                                        message: {
                                          'role': 'assistant',
                                          'content':
                                              activeLiveTurn['content'] ?? '',
                                          'reasoning':
                                              activeLiveTurn['reasoning'] ?? '',
                                          'activity':
                                              activeLiveTurn['activity'] ??
                                              const [],
                                          'truncated':
                                              activeLiveTurn['truncated'] ==
                                              true,
                                        },
                                      ),
                                    if (openedView == null)
                                      if (currentGuides case final tracker?)
                                        for (final guide in tracker.items)
                                          QueuedMessageBubble(
                                            key: ValueKey('guide-${guide.id}'),
                                            text: guide.text,
                                            attachments: [
                                              for (final file
                                                  in guide.attachments)
                                                file.payload,
                                            ],
                                            locked:
                                                guide.withdrawing || !online,
                                            status: guide.withdrawing
                                                ? 'Annullamento…'
                                                : 'Guida · in attesa',
                                            sendNowAction: false,
                                            deleteLabel: 'Annulla invio',
                                            onEdit: () => withdrawGuide(
                                              tracker,
                                              guide,
                                              edit: true,
                                            ),
                                            onDelete: () =>
                                                withdrawGuide(tracker, guide),
                                          ),
                                    if (openedView == null)
                                      if (currentQueue case final lane?)
                                        for (final draft in lane.drafts)
                                          QueuedMessageBubble(
                                            key: ValueKey(draft.id),
                                            text: draft.text,
                                            attachments: [
                                              for (final file
                                                  in draft.attachments)
                                                file.payload,
                                            ],
                                            locked: lane.operation != null,
                                            status: lane.operation == draft
                                                ? (lane.paused ??
                                                      (lane.steering
                                                          ? 'Invio guida…'
                                                          : 'Invio…'))
                                                : 'In coda',
                                            warning: lane.paused,
                                            onEdit: () =>
                                                editQueued(lane, draft),
                                            onDelete: () => setState(
                                              () => lane.remove(draft),
                                            ),
                                            onSendNow:
                                                online &&
                                                    lane.device == deviceId
                                                ? () =>
                                                      sendQueuedNow(lane, draft)
                                                : null,
                                            onResume:
                                                lane.paused != null &&
                                                    !lane.running &&
                                                    !busy &&
                                                    online
                                                ? () => resumeQueue(lane)
                                                : null,
                                          ),
                                    if (openedView == null &&
                                        (activeRequest ||
                                            activeLiveTurn != null))
                                      Padding(
                                        padding: const EdgeInsets.symmetric(
                                          vertical: 16,
                                        ),
                                        child: Row(
                                          children: [
                                            const SizedBox(
                                              width: 12,
                                              height: 12,
                                              child: CircularProgressIndicator(
                                                strokeWidth: 1.5,
                                              ),
                                            ),
                                            const SizedBox(width: 12),
                                            Expanded(
                                              child: Text(
                                                activeRequest &&
                                                        requestStatus ==
                                                            'pending'
                                                    ? 'In attesa del PC…'
                                                    : livePhase ??
                                                          'AuraChat sta lavorando…',
                                                style: const TextStyle(
                                                  color: muted,
                                                  fontSize: 14,
                                                ),
                                              ),
                                            ),
                                          ],
                                        ),
                                      ),
                                  ],
                                ),
                        ),
                      ),
                    ),
                    if (approvals.any(
                      (a) => a['conversation_id'] == conversationId,
                    ))
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          maxHeight: MediaQuery.sizeOf(context).height * .35,
                        ),
                        child: SingleChildScrollView(
                          child: Column(
                            children: approvals
                                .where(
                                  (a) => a['conversation_id'] == conversationId,
                                )
                                .map(
                                  (approval) => Padding(
                                    key: ValueKey('approval-${approval['id']}'),
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 20,
                                      vertical: 8,
                                    ),
                                    child: ConsentCard(
                                      approval: approval,
                                      onDecide: (allow, scope) => action(
                                        'approve',
                                        extra: {
                                          'approval_id': approval['id'],
                                          'allow': allow,
                                          'scope': ?scope,
                                        },
                                      ),
                                    ),
                                  ),
                                )
                                .toList(),
                          ),
                        ),
                      ),
                    if (questions.any(
                      (q) => q['conversation_id'] == conversationId,
                    ))
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          maxHeight: MediaQuery.sizeOf(context).height * .5,
                        ),
                        child: SingleChildScrollView(
                          child: Column(
                            children: questions
                                .where(
                                  (q) => q['conversation_id'] == conversationId,
                                )
                                .map(
                                  (question) => QuestionCard(
                                    key: ValueKey(question['id']),
                                    question: question,
                                    onSubmit: (answer) =>
                                        answerQuestion(question, answer),
                                  ),
                                )
                                .toList(),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ),
          // Skills has its own search field; a composer there would compete.
          bottomNavigationBar: libraryVisible && section == HomeSection.skills
              ? null
              : Padding(
                  padding: EdgeInsets.only(
                    bottom: MediaQuery.viewInsetsOf(context).bottom,
                  ),
                  child: SafeArea(
                    top: false,
                    child: Align(
                      heightFactor: 1,
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 760),
                        child: Padding(
                          key: const ValueKey('composer-area'),
                          padding: EdgeInsets.fromLTRB(
                            12,
                            8,
                            12,
                            keyboard ? 8 : 12,
                          ),
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              SkillPicker(
                                controller: composer,
                                focus: composerFocus,
                                enabled: !turnBusy && online,
                                hasProject: projectId != null,
                                skills: availableSkills,
                              ),
                              MentionPicker(
                                controller: composer,
                                focus: composerFocus,
                                agents: agents,
                                search: pathSearch,
                                enabled: online,
                                projectName: projectId == null
                                    ? null
                                    : projectName ?? 'progetto',
                                onPick: pickMention,
                              ),
                              if (keyboard && !micActive) composerOptions(),
                              ListenableBuilder(
                                listenable: attachments,
                                builder: (context, _) => AuraComposer(
                                  compact: !keyboard,
                                  micLevels: micLevels,
                                  controller: composer,
                                  focusNode: composerFocus,
                                  online: online,
                                  busy: turnBusy,
                                  showControls: false,
                                  allowQueue:
                                      conversationId != null &&
                                      pendingEditIndex == null,
                                  onSend: send,
                                  onStop: () => action('stop'),
                                  onAttach: attachFiles,
                                  attachments: Column(
                                    mainAxisSize: MainAxisSize.min,
                                    crossAxisAlignment:
                                        CrossAxisAlignment.stretch,
                                    children: [
                                      ListenableBuilder(
                                        listenable: composer,
                                        builder: (context, _) => MentionChips(
                                          mentions: activeMentions(
                                            composer.text,
                                            mentionPool,
                                          ),
                                          agents: agents,
                                          onRemove: (m) =>
                                              removeMention(composer, m),
                                        ),
                                      ),
                                      ComposerAttachmentStrip(
                                        files: attachments.items,
                                        preparing: attachments.preparing,
                                        onRemove: attachments.remove,
                                      ),
                                    ],
                                  ),
                                  hasAttachments: attachments.isNotEmpty,
                                  preparing: attachments.preparing > 0,
                                  modelName: modelName,
                                  permissionLabel: permissionLabel,
                                  models: modelChoices,
                                  selectedModel: selectedModelId,
                                  onModelSelected: selectModel,
                                  permissions: permissionChoices,
                                  selectedPermission: permissionMode,
                                  onPermissionSelected: applyPermission,
                                  micActive: micActive,
                                  micBusy: micTranscribing,
                                  onMic: online && !micTranscribing
                                      ? toggleMic
                                      : null,
                                  onMicCancel: cancelDictation,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
        ),
      ),
    );
  }
}

String remoteError(String? error) => switch (error) {
  'permissions_in_use' =>
    'Attendi che le chat del progetto abbiano terminato prima di cambiare i permessi.',
  'full_access_confirmation_required' =>
    'Conferma esplicitamente l’accesso completo prima di abilitarlo.',
  'desktop_restarted' =>
    'Il PC si è riavviato durante la richiesta. Controlla la chat prima di inviarla di nuovo.',
  'request_expired' =>
    'Il messaggio è scaduto mentre il PC era offline. Invialo di nuovo.',
  'chat_in_progress' =>
    'Questa chat è già in uso sul desktop. Attendi che termini.',
  'unsupported_remote_action' =>
    'Aggiorna AuraChat sul PC per usare questa funzione dal telefono.',
  'conversation_conflict' =>
    'La chat è cambiata su un altro dispositivo. Riaprila prima di riprovare.',
  'invalid_message_index' => EditUnavailable.message,
  'conversation_not_found' => 'Questa conversazione non è più disponibile.',
  'question_not_found' =>
    'La domanda è già stata risolta o non è più disponibile.',
  'invalid_question_answer' =>
    'La risposta non è valida. Ricontrolla le opzioni.',
  'no_api_key' || 'model_not_found' =>
    'Configura un modello sul desktop prima di inviare messaggi.',
  'context_too_large' =>
    'La conversazione supera il contesto del modello. Avvia una nuova chat o scegli un modello con un contesto più ampio.',
  'response_truncated' =>
    'Il modello ha raggiunto il limite di output. La risposta è incompleta: chiedi di continuare o rigenera dal desktop.',
  'response_filtered' =>
    'Il provider ha interrotto la risposta con il filtro dei contenuti. Controlla AuraChat sul PC.',
  'images_unsupported' =>
    'Il modello selezionato sul PC non legge le immagini. Scegline uno con supporto visivo.',
  'image_too_large' =>
    'Immagini troppo grandi: il limite è circa 6 MB in totale per messaggio.',
  'image_unreadable' =>
    'Impossibile leggere l’immagine. Usa un file PNG, JPEG, GIF, WebP o HEIC.',
  'attachments_missing' =>
    'Un allegato non è arrivato al PC. Invia di nuovo il messaggio.',
  'invalid_attachments' =>
    'Puoi allegare fino a 8 immagini e 4 file di testo UTF-8 (massimo 128 KB per file, 256 KB in totale).',
  'attachment_unsupported' =>
    'Puoi allegare immagini (PNG, JPEG, GIF, WebP, HEIC) e file di testo UTF-8 fino a 128 KB.',
  'attachment_unreadable' => 'Impossibile leggere il file selezionato.',
  'guidance_limit' =>
    'Guida troppo lunga o troppe guide in attesa. Attendi che il modello le legga.',
  'empty_message' => 'Scrivi un messaggio o allega un file.',
  'invalid_message_size' =>
    'Messaggio troppo grande per il controllo remoto. Accorcialo o invia meno allegati.',
  _ => 'Il desktop non ha completato la richiesta. Controlla AuraChat sul PC.',
};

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
};

String _stepLabel(Map event) {
  final title = (event['title'] ?? '').toString().trim();
  if (title.isNotEmpty) return title;
  final action = (event['action'] ?? '').toString();
  if (_actionLabels.containsKey(action)) return _actionLabels[action]!;
  if (action.isNotEmpty) return action;
  return switch (event['kind']) {
    'agent' => 'Agente',
    'approval' => 'Approvazione',
    'tool' => 'Strumento',
    _ => 'Attività',
  };
}

String _stepStatus(Object? status) => switch (status) {
  'running' => 'in corso',
  'reviewing' => 'in revisione',
  'waiting' || 'pending' => 'in attesa',
  'completed' || 'approved' => 'completato',
  'failed' || 'denied' => 'errore',
  'cancelled' || 'stopped' => 'interrotto',
  _ => '',
};

String _stepCommand(Map event) {
  final command = (event['command'] ?? '').toString().trim();
  if (command.isNotEmpty) return command;
  final arguments = event['arguments'];
  if (arguments is Map) {
    final program = arguments['program'];
    if (program is String) {
      final args = arguments['arguments'];
      final tail = args is List ? args.whereType<String>().join(' ') : '';
      return '$program $tail'.trim();
    }
  }
  return '';
}

class MessageView extends StatelessWidget {
  const MessageView({
    super.key,
    required this.message,
    this.live = false,
    this.onStopAgent,
    this.onStopShell,
    this.onEdit,
    this.byline,
    this.agents = const {},
    this.onOpenAgentChat,
  });
  final Map<String, dynamic> message;
  final bool live;
  final ValueChanged<String>? onStopAgent, onStopShell;
  final VoidCallback? onEdit;

  /// Live Super agents, to mark the `@Name` a user message mentioned.
  final Map<String, Map<String, dynamic>> agents;

  /// Opens a Super agent's direct chat from an `agent_reply` card.
  final ValueChanged<String>? onOpenAgentChat;

  /// The Super agent that wrote an assistant message; null for AuraChat.
  final AgentByline? byline;
  @override
  Widget build(BuildContext context) {
    final user = message['role'] == 'user';
    if (!user) {
      final turn = TurnHistory(
        message: message,
        live: live,
        onStopAgent: onStopAgent,
        onStopShell: onStopShell,
        onOpenAgentChat: onOpenAgentChat,
      );
      final author = byline;
      return Padding(
        padding: const EdgeInsets.only(bottom: 28),
        child: author == null
            ? turn
            : Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Semantics(
                    container: true,
                    label: [author.name, ?author.subtitle].join(', '),
                    excludeSemantics: true,
                    child: Padding(
                      padding: const EdgeInsets.only(bottom: 8),
                      child: Row(
                        children: [
                          AgentAvatar(
                            author.look,
                            size: 24,
                            paused: author.paused,
                          ),
                          const SizedBox(width: 8),
                          Flexible(
                            child: Text(
                              author.name,
                              key: const ValueKey('message-author'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontSize: 14,
                                fontWeight: FontWeight.w600,
                                color: textColor,
                              ),
                            ),
                          ),
                          if (author.subtitle case final via?) ...[
                            const SizedBox(width: 6),
                            Flexible(
                              child: Text(
                                via,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  fontSize: 13,
                                  color: muted,
                                ),
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                  turn,
                ],
              ),
      );
    }
    final content = message['content'] as String? ?? '';
    final images = messageImages(message['attachments']);
    final files = messageFiles(message['attachments']);
    final hasText = content.trim().isNotEmpty;
    final mentioned = [
      for (final name in mentionedNames(message['mentions'], agents))
        if (content.contains('@$name')) name,
    ];
    // Same order as the desktop: images, text, then file chips.
    return Padding(
      padding: const EdgeInsets.only(bottom: 28),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          if (images.isNotEmpty)
            LayoutBuilder(
              builder: (context, constraints) => ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: constraints.maxWidth * .88,
                ),
                child: MessageImages(images: images),
              ),
            ),
          if (images.isNotEmpty && hasText) const SizedBox(height: 8),
          if (hasText || images.isEmpty && files.isEmpty)
            LayoutBuilder(
              builder: (context, constraints) => Align(
                alignment: user ? Alignment.centerRight : Alignment.centerLeft,
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: constraints.maxWidth * (user ? .88 : 1),
                  ),
                  child: Container(
                    padding: user
                        ? const EdgeInsets.symmetric(
                            horizontal: 18,
                            vertical: 13,
                          )
                        : EdgeInsets.zero,
                    decoration: user
                        ? BoxDecoration(
                            color: bubble,
                            borderRadius: BorderRadius.circular(24),
                          )
                        : null,
                    child: mentioned.isNotEmpty
                        ? Text.rich(
                            key: const ValueKey('mention-bubble'),
                            TextSpan(
                              style: const TextStyle(
                                fontSize: 16,
                                height: 1.6,
                                color: textColor,
                              ),
                              children: mentionSpans(content, mentioned),
                            ),
                          )
                        : MarkdownBody(
                            data: content,
                            selectable: true,
                            blockSyntaxes: markdownTableSyntaxes,
                            builders: markdownTableBuilders,
                            styleSheet: MarkdownStyleSheet(
                              p: const TextStyle(
                                fontSize: 16,
                                height: 1.6,
                                color: textColor,
                              ),
                              code: const TextStyle(
                                color: orchid,
                                fontSize: 14,
                              ),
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
                  ),
                ),
              ),
            ),
          if (files.isNotEmpty) ...[
            if (images.isNotEmpty || hasText) const SizedBox(height: 8),
            LayoutBuilder(
              builder: (context, constraints) => ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: constraints.maxWidth * .88,
                ),
                child: MessageFiles(files: files),
              ),
            ),
          ],
          if (!live && onEdit != null)
            RDButton.icon(
              tooltip: 'Modifica messaggio',
              onPressed: onEdit,
              icon: const Icon(Icons.edit_outlined, size: 18, color: muted),
            ),
        ],
      ),
    );
  }
}

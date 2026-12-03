import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'companion.dart' show liveTurnRunning;
import 'agent_photo.dart';

typedef TurnBadge = ({
  String device,
  String chat,
  String turn,
  int started,
  int updated,
  String phase,
  String title,
  String preview,
  String? avatarUrl,
});

(String, String)? followedActivityTurn({
  required (String, String)? previous,
  required String? openChat,
  required Map<String, Map<String, dynamic>> live,
  int? now,
}) {
  final open = live[openChat];
  final id = open?['turn_id'];
  if (openChat != null &&
      id is String &&
      id.isNotEmpty &&
      liveTurnRunning(open, now)) {
    return (openChat, id);
  }
  if (previous != null && live[previous.$1]?['turn_id'] == previous.$2) {
    return previous;
  }
  return null;
}

TurnBadge? turnBadge(
  String? device,
  String? chat,
  String? title,
  Map<String, dynamic>? live, {
  int? now,
  String? avatarUrl,
}) {
  if (device == null || chat == null || live == null) {
    return null;
  }
  final turn = live['turn_id'],
      started = live['started_at'],
      updated = live['updated_at'];
  if (turn is! String ||
      turn.isEmpty ||
      started is! int ||
      started <= 0 ||
      updated is! int ||
      updated < started) {
    return null;
  }
  final phase = switch (live['status']) {
    'running' => liveTurnRunning(live, now) ? 'running' : 'stale',
    'completed' => 'completed',
    'cancelled' => 'cancelled',
    'failed' => 'failed',
    _ => null,
  };
  if (phase == null) return null;
  String clip(String value, int limit) =>
      String.fromCharCodes(value.trim().runes.take(limit));
  // Only the assistant's public reply goes to the Lock Screen, never prompts,
  // reasoning, command arguments, or paths from tool progress.
  final name = title?.trim();
  final content = live['content'];
  return (
    device: device,
    chat: chat,
    turn: turn,
    started: started,
    updated: updated,
    phase: phase,
    title: name == null || name.isEmpty ? 'AuraChat' : clip(name, 80),
    preview: phase == 'running' && content is String ? clip(content, 140) : '',
    avatarUrl: avatarUrl,
  );
}

class TurnActivity {
  TurnActivity(this.owner, this.register, this.onError);
  final String owner;
  final Future<void> Function(Map<String, String>) register;
  final void Function(Object) onError;
  static const channel = MethodChannel('dev.aurachat/turn_activity');
  static Future<void> tail = Future.value();
  TurnBadge? _latest;
  bool _sent = false;
  int _revision = 0;
  bool get supported => !kIsWeb && defaultTargetPlatform == TargetPlatform.iOS;

  void bind() {
    if (!supported) return;
    channel.setMethodCallHandler((call) async {
      if (call.method != 'token') throw MissingPluginException();
      final args = Map<String, String>.from(call.arguments as Map);
      final badge = _latest;
      if (args['owner'] == owner &&
          badge != null &&
          args['turn'] == badge.turn &&
          args['device'] == badge.device &&
          args['chat'] == badge.chat) {
        try {
          await register(args);
          return true;
        } on Exception catch (error) {
          onError(error);
        } on StateError catch (error) {
          onError(error);
        }
      }
      return false;
    });
  }

  void show(TurnBadge? next, {bool force = false, bool allowStart = false}) {
    if (!supported) return;
    final old = _latest;
    final same =
        next != null &&
        old != null &&
        next.turn == old.turn &&
        next.device == old.device &&
        next.chat == old.chat;
    if (same &&
        (next.updated < old.updated ||
            old.phase != 'running' &&
                old.phase != 'stale' &&
                old.phase != next.phase)) {
      return;
    }
    if (!force &&
        _sent &&
        (next == old ||
            same &&
                next.phase == old.phase &&
                next.title == old.title &&
                next.avatarUrl == old.avatarUrl &&
                next.updated ~/ 5000 == old.updated ~/ 5000)) {
      return;
    }
    _latest = next;
    _sent = true;
    final revision = ++_revision;
    tail = tail.then((_) async {
      if (revision != _revision) return;
      try {
        final photo = next != null && allowStart && next.phase == 'running'
            ? await agentPhoto(next.avatarUrl)
            : null;
        if (revision != _revision) return;
        await channel.invokeMethod<void>('sync', {
          'owner': owner,
          if (next != null) ...{
            'allowStart': allowStart,
            'device': next.device,
            'chat': next.chat,
            'turn': next.turn,
            'started': next.started,
            'updated': next.updated,
            'title': next.title,
            'preview': next.preview,
            'phase': next.phase,
            if (photo != null) 'avatar': activityPhoto(photo),
          },
        });
      } on PlatformException catch (error) {
        _sent = false;
        onError(error);
      } on MissingPluginException catch (error) {
        onError(error);
      }
    });
  }

  void dispose() {
    if (!supported) return;
    channel.setMethodCallHandler(null);
    show(null, force: true);
  }
}

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:image/image.dart' as img;

/// Super agent avatars as `desktop/ui/agent-kit.js` draws them: a monogram
/// on a radial gradient of the agent colour, or the agent's image URL over it.
const agentDefaultColor = '#8B3FE0';

final _shortHex = RegExp(r'^[0-9a-fA-F]{3}$');
final _longHex = RegExp(r'^[0-9a-fA-F]{6}$');

/// `#abc`, `abc`, `#AABBCC` or `aabbcc` -> `#AABBCC`; anything else -> null.
String? parseAgentColor(Object? value) {
  var hex = (value is String ? value : '').trim();
  if (hex.startsWith('#')) hex = hex.substring(1);
  if (_shortHex.hasMatch(hex)) hex = hex.split('').map((c) => '$c$c').join();
  return _longHex.hasMatch(hex) ? '#${hex.toUpperCase()}' : null;
}

/// The two visible characters of `avatar_text`, else the name's first one in
/// upper case, else `?`. An emoji or an accented letter counts as one.
String agentMonogram({Object? avatarText, Object? name}) {
  final text = (avatarText is String ? avatarText : '').trim();
  if (text.isNotEmpty) return text.characters.take(2).toString();
  final initial = (name is String ? name : '').trim().characters.take(1);
  return initial.isEmpty ? '?' : initial.toString().toUpperCase();
}

int _rgb(String hex) => int.parse(hex.substring(1), radix: 16);

/// The gradient stops: 45% toward white, the colour, 45% toward black.
List<int> agentGradientRgb(Object? color) {
  final base = _rgb(parseAgentColor(color) ?? agentDefaultColor);
  int mix(int to) {
    var out = 0;
    for (final shift in [16, 8, 0]) {
      final channel = base >> shift & 0xff;
      out |= (channel + (to - channel) * .45).round() << shift;
    }
    return out;
  }

  return [mix(255), base, mix(0)];
}

/// Avatar data of an agent document or an agent push.
class AgentLook {
  const AgentLook({
    required this.monogram,
    required this.colors,
    this.name,
    this.imageUrl,
  });

  factory AgentLook.of(Map<String, dynamic>? agent, {String? fallbackName}) {
    final name = agent?['name'] is String
        ? agent!['name'] as String
        : fallbackName;
    final url = agent?['avatar_url'] is String
        ? (agent!['avatar_url'] as String).trim()
        : '';
    return AgentLook(
      name: name,
      monogram: agentMonogram(avatarText: agent?['avatar_text'], name: name),
      colors: agentGradientRgb(agent?['avatar_color']),
      imageUrl: _httpUrl.hasMatch(url) ? url : null,
    );
  }

  final String? name;
  final String monogram;
  final List<int> colors;

  /// `avatar_url` of the agent: drawn over the monogram, which shows again
  /// when the image cannot load.
  final String? imageUrl;
}

final _httpUrl = RegExp(r'^https?://[^\s/]+\S*$', caseSensitive: false);

class AgentAvatar extends StatelessWidget {
  const AgentAvatar(this.look, {super.key, this.size = 28, this.paused = false});

  final AgentLook look;
  final double size;
  final bool paused;

  @override
  Widget build(BuildContext context) {
    final monogram = Text(
      look.monogram,
      maxLines: 1,
      overflow: TextOverflow.clip,
      textScaler: TextScaler.noScaling,
      style: TextStyle(
        color: const Color(0xffffffff),
        fontWeight: FontWeight.w600,
        fontSize: size * .4,
        height: 1,
        letterSpacing: size * .004,
      ),
    );
    final url = look.imageUrl;
    final avatar = ExcludeSemantics(
      child: Container(
        width: size,
        height: size,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          // CSS `circle at 30% 25%`, farthest corner: radius 1.026 x side.
          gradient: RadialGradient(
            center: const Alignment(-.4, -.5),
            radius: 1.026,
            colors: [for (final c in look.colors) Color(0xff000000 | c)],
            stops: const [0, .5, 1],
          ),
          border: Border.all(color: const Color(0x24ffffff)),
        ),
        child: url == null
            ? monogram
            : Stack(
                fit: StackFit.expand,
                children: [
                  Center(child: monogram),
                  ClipOval(
                    child: Image.network(
                      url,
                      fit: BoxFit.cover,
                      gaplessPlayback: true,
                      errorBuilder: (context, error, stack) =>
                          const SizedBox.shrink(),
                    ),
                  ),
                ],
              ),
      ),
    );
    if (!paused) return avatar;
    return ColorFiltered(
      colorFilter: const ColorFilter.matrix([
        .3, .5, .1, 0, 0, //
        .3, .5, .1, 0, 0,
        .3, .5, .1, 0, 0,
        0, 0, 0, 1, 0,
      ]),
      child: avatar,
    );
  }
}

/// Header of an assistant message written by a Super agent: its
/// `ChatMessage.author`, or the chat's own agent in an agent chat. Null for
/// AuraChat's messages (contracts §4.6 «Authorship»).
class AgentByline {
  const AgentByline({required this.look, this.via = const [], this.paused = false});

  final AgentLook look;

  /// Names of the agents the message was relayed through.
  final List<String> via;
  final bool paused;

  static AgentByline? of(
    Map<String, dynamic> message, {
    Map<String, dynamic>? chat,
    Map<String, Map<String, dynamic>> agents = const {},
  }) {
    if (message['role'] == 'user') return null;
    final author = message['author'];
    final id = author is Map && author['agent_id'] is String
        ? author['agent_id'] as String
        : chat?['agent_id'] is String
        ? chat!['agent_id'] as String
        : null;
    if (id == null || id.isEmpty) return null;
    final agent = agents[id];
    final via = author is Map && author['via'] is List
        ? [
            for (final hop in author['via'] as List)
              if (hop is String && hop != id)
                (agents[hop]?['name'] as String?)?.trim().isNotEmpty == true
                    ? (agents[hop]!['name'] as String).trim()
                    : 'un agente',
          ]
        : const <String>[];
    return AgentByline(
      look: AgentLook.of(agent, fallbackName: 'Agente'),
      via: via,
      paused: agent?['state'] == 'paused',
    );
  }

  String get name {
    final name = look.name?.trim() ?? '';
    return name.isEmpty ? 'Agente' : name;
  }

  String? get subtitle => via.isEmpty ? null : 'tramite ${via.join(', ')}';
}

/// PNG of the avatar for notification icons, drawable in a background
/// isolate. The bundled bitmap font covers ASCII only: other monograms
/// (accents, emoji) leave the disc without text.
Uint8List agentAvatarPng(AgentLook look, {int size = 96}) {
  final image = img.Image(width: size, height: size, numChannels: 4);
  final cx = size * .3, cy = size * .25, reach = size * 1.026;
  final r = size / 2;
  int lerp(int a, int b, double t) => (a + (b - a) * t).round();
  int channel(int rgb, int shift) => rgb >> shift & 0xff;
  for (var y = 0; y < size; y++) {
    for (var x = 0; x < size; x++) {
      final px = x + .5, py = y + .5;
      final edge = r - math.sqrt(math.pow(px - r, 2) + math.pow(py - r, 2));
      final alpha = (edge + .5).clamp(0, 1).toDouble();
      if (alpha == 0) continue;
      final t =
          (math.sqrt(math.pow(px - cx, 2) + math.pow(py - cy, 2)) / reach)
              .clamp(0, 1)
              .toDouble();
      final from = t < .5 ? look.colors[0] : look.colors[1];
      final to = t < .5 ? look.colors[1] : look.colors[2];
      final k = t < .5 ? t * 2 : (t - .5) * 2;
      image.setPixelRgba(
        x,
        y,
        lerp(channel(from, 16), channel(to, 16), k),
        lerp(channel(from, 8), channel(to, 8), k),
        lerp(channel(from, 0), channel(to, 0), k),
        (alpha * 255).round(),
      );
    }
  }
  final text = look.monogram;
  if (text.codeUnits.every((c) => c >= 0x21 && c < 0x7f)) {
    final font = img.arial48;
    var width = 0, top = 1 << 30, bottom = 0;
    for (final c in text.codeUnits) {
      final glyph = font.characters[c];
      if (glyph == null) continue;
      width += glyph.xAdvance;
      top = math.min(top, glyph.yOffset);
      bottom = math.max(bottom, glyph.yOffset + glyph.height);
    }
    if (width > 0) {
      final glyphs = img.Image(width: width, height: bottom, numChannels: 4);
      img.drawString(
        glyphs,
        text,
        font: font,
        x: 0,
        y: 0,
        color: img.ColorRgba8(255, 255, 255, 255),
      );
      final cropped = img.copyCrop(
        glyphs,
        x: 0,
        y: top,
        width: width,
        height: bottom - top,
      );
      // Ink about as tall as the CSS font size (40% of the disc), and never
      // wider than the disc's inner part.
      final scale = math.min(
        size * .3 / cropped.height,
        size * .62 / cropped.width,
      );
      final scaled = img.copyResize(
        cropped,
        height: math.max(1, (cropped.height * scale).round()),
        width: math.max(1, (cropped.width * scale).round()),
        interpolation: img.Interpolation.average,
      );
      img.compositeImage(
        image,
        scaled,
        dstX: ((size - scaled.width) / 2).round(),
        dstY: ((size - scaled.height) / 2).round(),
      );
    }
  }
  return img.encodePng(image);
}

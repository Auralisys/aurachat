import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/workspace_sessions_test.dart' as sessions;

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const previewKey = ValueKey('session-preview');
  final previews = <Map<String, String>>[];
  sessions.workspaceSessionTests(
    previewKey: previewKey,
    capture: (tester, name) async {
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(previewKey),
      );
      final image = await boundary.toImage(pixelRatio: 2);
      try {
        final data = await image.toByteData(format: ui.ImageByteFormat.png);
        if (data == null) throw StateError('Preview capture returned no image');
        previews.add({
          'name': name,
          'png': base64Encode(data.buffer.asUint8List()),
        });
        binding.reportData = {'previews': previews};
      } finally {
        image.dispose();
      }
    },
  );
}

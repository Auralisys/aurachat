import 'dart:io';
import 'dart:typed_data';

import 'package:aurachat_mobile/agent_photo.dart';
import 'package:image/image.dart' as img;
import 'package:flutter_test/flutter_test.dart';

void main() {
  test(
    'URL avatars are bounded, cached and keep their image in ActivityKit',
    () async {
      final original = img.Image(width: 180, height: 90);
      img.fill(original, color: img.ColorRgb8(12, 130, 220));
      final png = img.encodePng(original);
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      var requests = 0;
      server.listen((request) async {
        requests++;
        request.response.headers.contentType = ContentType('image', 'png');
        request.response.add(png);
        await request.response.close();
      });
      try {
        final url = 'http://127.0.0.1:${server.port}/avatar.png';
        final photo = await agentPhoto(url);
        expect(photo, isNotNull);
        expect(await agentPhoto(url), same(photo));
        expect(requests, 1);
        final image = img.decodePng(photo!)!;
        expect((image.width, image.height), (96, 96));
        expect(image.getPixel(48, 48).b, 220);
        final tiny = activityPhoto(photo);
        expect(tiny.length, lessThanOrEqualTo(1400));
        expect(img.decodeJpg(tiny)!.getPixel(20, 20).b, greaterThan(200));
        expect(await agentPhoto('file:///private/avatar.png'), isNull);
        expect(
          () => resizeAgentPhoto(Uint8List.fromList([1, 2, 3])),
          throwsFormatException,
        );
        expect(
          () => resizeAgentPhoto(Uint8List(2 * 1024 * 1024 + 1)),
          throwsFormatException,
        );
      } finally {
        await server.close(force: true);
      }
    },
  );
}

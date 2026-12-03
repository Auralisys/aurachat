import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:image/image.dart' as img;

const _maxPhotoBytes = 2 * 1024 * 1024;
final _photos = <String, Future<Uint8List?>>{};

/// A bounded, in-memory cache, also usable by the Android background isolate.
Future<Uint8List?> agentPhoto(String? url) {
  if (url == null) return Future.value();
  final uri = Uri.tryParse(url);
  if (uri == null ||
      !{'http', 'https'}.contains(uri.scheme) ||
      uri.host.isEmpty ||
      uri.userInfo.isNotEmpty ||
      url.length > 2048) {
    debugPrint('Agent avatar: invalid image URL.');
    return Future.value();
  }
  if (_photos.containsKey(url)) return _photos[url]!;
  if (_photos.length >= 24) _photos.remove(_photos.keys.first);
  final pending = _downloadPhoto(uri);
  _photos[url] = pending;
  unawaited(
    pending.then((photo) {
      if (photo == null && identical(_photos[url], pending)) {
        _photos.remove(url);
      }
    }),
  );
  return pending;
}

Future<Uint8List?> _downloadPhoto(Uri uri) async {
  final client = HttpClient()..connectionTimeout = const Duration(seconds: 3);
  try {
    return await (() async {
      final request = await client.getUrl(uri);
      request.maxRedirects = 3;
      final response = await request.close();
      if (response.statusCode != 200 ||
          response.contentLength > _maxPhotoBytes) {
        throw const HttpException('Avatar response rejected');
      }
      final bytes = BytesBuilder(copy: false);
      await for (final chunk in response) {
        if (bytes.length + chunk.length > _maxPhotoBytes) {
          throw const HttpException('Avatar exceeds byte limit');
        }
        bytes.add(chunk);
      }
      return compute(resizeAgentPhoto, bytes.takeBytes());
    })().timeout(const Duration(seconds: 3));
  } on IOException catch (error) {
    debugPrint('Agent avatar unavailable: ${error.runtimeType}.');
  } on TimeoutException {
    debugPrint('Agent avatar download timed out.');
  } on FormatException {
    debugPrint('Agent avatar is not a supported image.');
  } on img.ImageException {
    debugPrint('Agent avatar could not be decoded.');
  } on RangeError {
    debugPrint('Agent avatar contains malformed image data.');
  } finally {
    client.close(force: true);
  }
  return null;
}

Uint8List resizeAgentPhoto(Uint8List bytes) {
  if (bytes.length > _maxPhotoBytes) {
    throw const FormatException('Avatar too large');
  }
  final decoder = img.findDecoderForData(bytes);
  final info = decoder?.startDecode(bytes);
  if (info == null ||
      info.width <= 0 ||
      info.height <= 0 ||
      info.width * info.height > 16000000) {
    throw const FormatException('Invalid avatar dimensions');
  }
  final image = decoder!.decodeFrame(0);
  if (image == null) throw const FormatException('Invalid avatar image');
  return img.encodePng(
    img.copyResizeCropSquare(
      image,
      size: 96,
      interpolation: img.Interpolation.average,
    ),
  );
}

/// ActivityKit attributes plus state must fit in 4 KB, including base64 overhead.
Uint8List activityPhoto(Uint8List png) {
  final image = img.decodePng(png)!;
  final jpeg = img.encodeJpg(
    img.copyResizeCropSquare(
      image,
      size: 40,
      interpolation: img.Interpolation.average,
    ),
    quality: 50,
  );
  if (jpeg.length <= 1400) return jpeg;
  return img.encodeJpg(
    img.copyResizeCropSquare(
      image,
      size: 24,
      interpolation: img.Interpolation.average,
    ),
    quality: 40,
  );
}

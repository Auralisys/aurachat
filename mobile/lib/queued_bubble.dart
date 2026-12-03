import 'package:flutter/material.dart';

import 'attachment_views.dart';
import 'message_images.dart';
import 'ui.dart';

/// Draft della coda mostrato come bolla utente, con stato e azioni.
class QueuedMessageBubble extends StatelessWidget {
  const QueuedMessageBubble({
    super.key,
    required this.text,
    required this.status,
    this.attachments = const [],
    this.locked = false,
    this.warning,
    this.onEdit,
    this.onDelete,
    this.onSendNow,
    this.onResume,
    this.sendNowAction = true,
    this.deleteLabel = 'Cancella',
  });

  final String text;
  final String status;

  /// Payloads in the wire shape, as in history messages.
  final List<Map<String, dynamic>> attachments;
  final bool locked;
  final String? warning;
  final VoidCallback? onEdit, onDelete, onSendNow, onResume;
  final bool sendNowAction;
  final String deleteLabel;

  @override
  Widget build(BuildContext context) {
    final images = messageImages(attachments);
    final files = messageFiles(attachments);
    // No empty text bubble for attachments-only drafts: the status line above
    // already marks them as queued.
    final showText = text.isNotEmpty || images.isEmpty && files.isEmpty;
    Widget narrow(Widget child) => LayoutBuilder(
      builder: (context, constraints) => ConstrainedBox(
        constraints: BoxConstraints(maxWidth: constraints.maxWidth * .88),
        child: child,
      ),
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: 28),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Padding(
            padding: const EdgeInsets.only(right: 2, bottom: 2),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                Text(
                  status,
                  style: const TextStyle(
                    fontSize: 12,
                    height: 1.3,
                    fontWeight: FontWeight.w600,
                    color: muted,
                  ),
                ),
                Builder(
                  builder: (anchor) => RDButton.icon(
                    tooltip: 'Azioni messaggio in coda',
                    icon: const Icon(
                      Icons.more_horiz_rounded,
                      size: 20,
                      color: muted,
                    ),
                    padding: EdgeInsets.zero,
                    onPressed: () async {
                      final value = await showGlassMenu<_QueueAction>(
                        context: anchor,
                        title: status,
                        entries: [
                          if (sendNowAction)
                            GlassMenuEntry(
                              value: _QueueAction.sendNow,
                              label: 'Invia subito',
                              icon: Icons.arrow_upward_rounded,
                              enabled: !locked && onSendNow != null,
                            ),
                          GlassMenuEntry(
                            value: _QueueAction.edit,
                            label: 'Modifica',
                            icon: Icons.edit_outlined,
                            enabled: !locked && onEdit != null,
                          ),
                          GlassMenuEntry(
                            value: _QueueAction.delete,
                            label: deleteLabel,
                            icon: Icons.delete_outline_rounded,
                            enabled: !locked && onDelete != null,
                            destructive: true,
                          ),
                        ],
                      );
                      if (!anchor.mounted || locked || value == null) return;
                      switch (value) {
                        case _QueueAction.sendNow:
                          onSendNow?.call();
                        case _QueueAction.edit:
                          onEdit?.call();
                        case _QueueAction.delete:
                          onDelete?.call();
                      }
                    },
                  ),
                ),
              ],
            ),
          ),
          if (images.isNotEmpty) narrow(MessageImages(images: images)),
          if (images.isNotEmpty && showText) const SizedBox(height: 8),
          if (showText)
            LayoutBuilder(
              builder: (context, constraints) => Align(
                alignment: Alignment.centerRight,
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: constraints.maxWidth * .88,
                  ),
                  child: CustomPaint(
                    foregroundPainter: const _QueuedBorder(),
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 18,
                        vertical: 13,
                      ),
                      decoration: BoxDecoration(
                        color: bubble,
                        borderRadius: BorderRadius.circular(18),
                      ),
                      child: Text(
                        text,
                        style: const TextStyle(
                          fontSize: 16,
                          height: 1.6,
                          color: textColor,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          if (files.isNotEmpty) ...[
            if (images.isNotEmpty || showText) const SizedBox(height: 8),
            narrow(MessageFiles(files: files)),
          ],
          if (warning != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  Flexible(
                    child: Text(
                      warning!,
                      textAlign: TextAlign.right,
                      style: const TextStyle(
                        fontSize: 12,
                        height: 1.4,
                        color: muted,
                      ),
                    ),
                  ),
                  if (onResume != null) ...[
                    const SizedBox(width: 8),
                    RDButton.text(
                      onPressed: locked ? null : onResume,
                      style: TextButton.styleFrom(
                        minimumSize: const Size(48, 48),
                      ),
                      child: const Text('Riprendi'),
                    ),
                  ],
                ],
              ),
            ),
        ],
      ),
    );
  }
}

enum _QueueAction { sendNow, edit, delete }

class _QueuedBorder extends CustomPainter {
  const _QueuedBorder();

  @override
  void paint(Canvas canvas, Size size) {
    final path = Path()
      ..addRRect(
        RRect.fromRectAndRadius(
          (Offset.zero & size).deflate(.5),
          const Radius.circular(17.5),
        ),
      );
    final paint = Paint()
      ..color = orchid
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;
    for (final metric in path.computeMetrics()) {
      for (var start = 0.0; start < metric.length; start += 6) {
        canvas.drawPath(metric.extractPath(start, start + 3), paint);
      }
    }
  }

  @override
  bool shouldRepaint(covariant _QueuedBorder oldDelegate) => false;
}

import 'dart:math' as math;

import 'package:flutter/material.dart';

import 'ui.dart' show GlassSurface, muted, panel, raised, textColor;
import 'rd_controls.dart';

class GlassMenuEntry<T> {
  const GlassMenuEntry({
    required this.value,
    required this.label,
    this.icon,
    this.subtitle,
    this.enabled = true,
    this.selected = false,
    this.destructive = false,
  });
  final T value;
  final String label;
  final IconData? icon;
  final String? subtitle;
  final bool enabled, selected, destructive;
}

Future<T?> showGlassMenu<T>({
  required BuildContext context,
  required List<GlassMenuEntry<T>> entries,
  String? title,
  double width = 280,
  bool coverAnchor = false,
}) {
  final navigator = Navigator.of(context, rootNavigator: true);
  final overlay = navigator.overlay!.context.findRenderObject() as RenderBox;
  final box = context.findRenderObject() as RenderBox;
  final anchor = box.localToGlobal(Offset.zero, ancestor: overlay) & box.size;
  final themes = InheritedTheme.capture(from: context, to: navigator.context);
  return showGeneralDialog<T>(
    context: context,
    barrierDismissible: true,
    barrierColor: Colors.transparent,
    barrierLabel: MaterialLocalizations.of(context).modalBarrierDismissLabel,
    requestFocus: true,
    transitionDuration: MediaQuery.disableAnimationsOf(context)
        ? Duration.zero
        : const Duration(milliseconds: 200),
    transitionBuilder: (context, animation, secondary, child) =>
        ScaleTransition(
          scale: Tween(begin: .96, end: 1.0).animate(
            CurvedAnimation(parent: animation, curve: Curves.easeOutCubic),
          ),
          alignment: Alignment(
            anchor.center.dx / overlay.size.width * 2 - 1,
            anchor.center.dy / overlay.size.height * 2 - 1,
          ),
          child: child,
        ),
    pageBuilder: (context, _, _) {
      final media = MediaQuery.of(context);
      return themes.wrap(
        CustomSingleChildLayout(
          delegate: _MenuPosition(
            anchor,
            width,
            coverAnchor,
            EdgeInsets.fromLTRB(
              media.padding.left + 20,
              media.padding.top + 8,
              media.padding.right + 20,
              math.max(media.padding.bottom, media.viewInsets.bottom) + 12,
            ),
          ),
          child: Material(
            type: MaterialType.transparency,
            child: GlassSurface(
              borderRadius: BorderRadius.circular(28),
              child: SingleChildScrollView(
                padding: const EdgeInsets.symmetric(vertical: 12),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    if (title != null)
                      Padding(
                        padding: const EdgeInsets.fromLTRB(20, 4, 20, 10),
                        child: Text(
                          title,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: muted,
                            fontSize: 13,
                            height: 1.3,
                          ),
                        ),
                      ),
                    for (final entry in entries)
                      GlassMenuRow<T>(
                        entry: entry,
                        onTap: () => Navigator.pop(context, entry.value),
                      ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
    },
  );
}

class GlassMenuRow<T> extends StatelessWidget {
  const GlassMenuRow({super.key, required this.entry, required this.onTap});
  final GlassMenuEntry<T> entry;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final color = !entry.enabled
        ? muted
        : entry.destructive
        ? const Color(0xffff8e98)
        : textColor;
    return Semantics(
      selected: entry.selected,
      child: RDGestureDetector(
        onTap: entry.enabled ? onTap : null,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 13),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 26),
            child: Row(
              children: [
                if (entry.icon != null) ...[
                  Icon(entry.icon, color: color, size: 23),
                  const SizedBox(width: 14),
                ],
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        entry.label,
                        style: TextStyle(
                          color: color,
                          fontSize: 16,
                          height: 1.3,
                        ),
                      ),
                      if (entry.subtitle != null)
                        Padding(
                          padding: const EdgeInsets.only(top: 3),
                          child: Text(
                            entry.subtitle!,
                            style: const TextStyle(
                              color: muted,
                              fontSize: 12,
                              height: 1.35,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
                if (entry.selected) ...[
                  const SizedBox(width: 10),
                  Icon(Icons.check_rounded, color: color, size: 20),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class RDSelect<T> extends StatelessWidget {
  const RDSelect({
    super.key,
    required this.value,
    required this.label,
    required this.entries,
    required this.onChanged,
    this.chip = false,
  });
  final T? value;
  final String label;
  final List<GlassMenuEntry<T>> entries;
  final ValueChanged<T>? onChanged;

  /// Compact pill for a filter row; [label] titles the menu only.
  final bool chip;

  @override
  Widget build(BuildContext context) {
    final selected = entries.where((e) => e.value == value).firstOrNull;
    final enabled = onChanged != null;
    return RDGestureDetector(
      label: label,
      onTap: onChanged == null
          ? null
          : () async {
              final choice = await showGlassMenu<T>(
                context: context,
                title: label,
                entries: [
                  for (final entry in entries)
                    GlassMenuEntry(
                      value: entry.value,
                      label: entry.label,
                      selected: entry.value == value,
                      enabled: entry.enabled,
                    ),
                ],
                width: chip
                    ? 280
                    : (MediaQuery.sizeOf(context).width - 40).clamp(0, 480),
              );
              if (context.mounted && choice != null) onChanged?.call(choice);
            },
      child: chip
          ? Padding(
              // 36 px pill inside a 48 px touch target.
              padding: const EdgeInsets.symmetric(vertical: 6),
              child: DecoratedBox(
                decoration: ShapeDecoration(
                  shape: const StadiumBorder(),
                  // The first entry is the default ("all", "7 days").
                  color: value == entries.firstOrNull?.value ? panel : raised,
                ),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(14, 8, 10, 8),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        selected?.label ?? label,
                        maxLines: 1,
                        style: TextStyle(
                          color: enabled ? textColor : muted,
                          fontSize: 14,
                          height: 1.4,
                        ),
                      ),
                      const SizedBox(width: 4),
                      Icon(
                        Icons.expand_more_rounded,
                        size: 18,
                        color: enabled ? muted : muted.withValues(alpha: .5),
                      ),
                    ],
                  ),
                ),
              ),
            )
          : InputDecorator(
              decoration: InputDecoration(
                labelText: label,
                enabled: onChanged != null,
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      selected?.label ?? '',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                  const Icon(Icons.expand_more_rounded, size: 20),
                ],
              ),
            ),
    );
  }
}

class _MenuPosition extends SingleChildLayoutDelegate {
  _MenuPosition(this.anchor, this.width, this.coverAnchor, this.insets);
  final Rect anchor;
  final double width;
  final bool coverAnchor;
  final EdgeInsets insets;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final available = math.max(0.0, constraints.maxWidth - insets.horizontal);
    final resolved = math.min(width, available);
    return BoxConstraints(
      minWidth: resolved,
      maxWidth: resolved,
      maxHeight: math.max(0, constraints.maxHeight - insets.vertical),
    );
  }

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    final left = (anchor.right - childSize.width).clamp(
      insets.left,
      math.max(insets.left, size.width - insets.right - childSize.width),
    );
    final bottom = size.height - insets.bottom;
    final below = coverAnchor ? anchor.top : anchor.bottom + 8;
    final top = below + childSize.height <= bottom
        ? below
        : anchor.top - childSize.height - 8;
    return Offset(
      left.toDouble(),
      top.clamp(insets.top, math.max(insets.top, bottom - childSize.height)),
    );
  }

  @override
  bool shouldRelayout(_MenuPosition oldDelegate) =>
      anchor != oldDelegate.anchor ||
      width != oldDelegate.width ||
      coverAnchor != oldDelegate.coverAnchor ||
      insets != oldDelegate.insets;
}

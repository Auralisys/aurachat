import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// The supplied RD press feedback, without rdcore or analytics.
class RDGestureDetector extends StatefulWidget {
  const RDGestureDetector({
    super.key,
    required this.child,
    this.onTap,
    this.enableFeedback = true,
    this.label,
    this.hint,
    this.excludeSemantics = false,
    this.button = true,
    this.focusable = true,
    this.borderRadius = const BorderRadius.all(Radius.circular(12)),
  });

  final Widget child;
  final VoidCallback? onTap;
  final bool enableFeedback, excludeSemantics, button, focusable;
  final String? label, hint;
  final BorderRadius borderRadius;

  @override
  State<RDGestureDetector> createState() => _RDGestureDetectorState();
}

class _RDGestureDetectorState extends State<RDGestureDetector> {
  static const release = Duration(milliseconds: 200);
  bool highlighted = false, focused = false;
  Timer? cooldown;

  void highlight(bool value) {
    if (highlighted != value) setState(() => highlighted = value);
  }

  void performTap() {
    if (widget.onTap == null || cooldown != null) return;
    // The gesture arena must accept the tap first: dragging never activates.
    cooldown = Timer(release, () => cooldown = null);
    if (widget.enableFeedback) HapticFeedback.selectionClick();
    widget.onTap!();
  }

  @override
  void didUpdateWidget(RDGestureDetector oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.onTap == null) {
      highlighted = false;
      cooldown?.cancel();
      cooldown = null;
    }
  }

  @override
  void dispose() {
    cooldown?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onTap != null;
    return FocusableActionDetector(
      enabled: enabled && widget.focusable,
      mouseCursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onShowFocusHighlight: (value) => setState(() => focused = value),
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
      },
      actions: {
        ActivateIntent: CallbackAction<ActivateIntent>(
          onInvoke: (_) {
            performTap();
            return null;
          },
        ),
      },
      child: Semantics(
        button: widget.button,
        enabled: enabled,
        label: widget.label,
        hint: widget.hint,
        excludeSemantics: widget.excludeSemantics,
        onTap: enabled ? performTap : null,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          excludeFromSemantics: true,
          onTapDown: enabled
              ? (_) {
                  if (cooldown == null) highlight(true);
                }
              : null,
          onTapUp: enabled ? (_) => highlight(false) : null,
          onTapCancel: enabled ? () => highlight(false) : null,
          onTap: enabled ? performTap : null,
          child: DecoratedBox(
            position: DecorationPosition.foreground,
            decoration: BoxDecoration(
              borderRadius: widget.borderRadius,
              border: focused
                  ? Border.all(
                      color: Theme.of(context).colorScheme.primary,
                      width: 2,
                    )
                  : null,
            ),
            child: AnimatedOpacity(
              duration: highlighted || MediaQuery.disableAnimationsOf(context)
                  ? Duration.zero
                  : release,
              opacity: highlighted ? .6 : 1,
              child: widget.child,
            ),
          ),
        ),
      ),
    );
  }
}

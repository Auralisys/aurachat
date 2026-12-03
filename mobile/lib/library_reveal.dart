import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';

import 'ui.dart' show RDGestureDetector, sidebar;

/// The library stays below the chat; only the current content plane travels.
class LibraryReveal extends StatefulWidget {
  const LibraryReveal({
    super.key,
    required this.library,
    required this.child,
    required this.onChanged,
  });
  final Widget library, child;
  final ValueChanged<bool> onChanged;

  @override
  State<LibraryReveal> createState() => LibraryRevealState();
}

class LibraryRevealState extends State<LibraryReveal>
    with SingleTickerProviderStateMixin {
  late final motion = AnimationController(vsync: this)
    ..addListener(notifyVisibility)
    ..addStatusListener((_) => notifyVisibility());
  final libraryFocus = FocusScopeNode(debugLabel: 'Library');
  bool exposed = false;
  int trajectory = 0;
  bool get isOpen => exposed;
  double get width => math.min(MediaQuery.sizeOf(context).width * .82, 390);

  void notifyVisibility() {
    final next = motion.value > 0 || motion.isAnimating;
    if (next == exposed) return;
    exposed = next;
    widget.onChanged(next);
  }

  void open() {
    FocusManager.instance.primaryFocus?.unfocus();
    settle(true);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && exposed) libraryFocus.requestFocus();
    });
  }

  void close() => settle(false);

  void settle(bool open, [double velocity = 0]) {
    final revision = ++trajectory;
    if (open && !exposed) {
      exposed = true;
      widget.onChanged(true);
    }
    if (MediaQuery.disableAnimationsOf(context)) {
      motion.value = open ? 1 : 0;
      notifyVisibility();
      return;
    }
    motion
        .animateWith(
          SpringSimulation(
            const SpringDescription(mass: 1, stiffness: 420, damping: 42),
            motion.value,
            open ? 1 : 0,
            velocity,
            tolerance: const Tolerance(distance: .001, velocity: .001),
          ),
        )
        .then((_) {
          if (!mounted || revision != trajectory) return;
          motion.value = open ? 1 : 0;
          notifyVisibility();
        });
  }

  @override
  void dispose() {
    motion.dispose();
    libraryFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RawGestureDetector(
    gestures: {
      _LibraryDrag: GestureRecognizerFactoryWithHandlers<_LibraryDrag>(
        _LibraryDrag.new,
        (gesture) => gesture
          ..allowAnywhere = exposed
          ..onStart = (_) {
            trajectory++;
            motion.stop();
            FocusManager.instance.primaryFocus?.unfocus();
          }
          ..onUpdate = (details) {
            motion.value = (motion.value + details.primaryDelta! / width).clamp(
              0,
              1,
            );
          }
          ..onEnd = (details) {
            final speed = details.primaryVelocity ?? 0;
            settle(
              speed.abs() > 450 ? speed > 0 : motion.value >= .5,
              speed / width,
            );
          }
          ..onCancel = () => settle(motion.value >= .5),
      ),
    },
    child: AnimatedBuilder(
      animation: motion,
      builder: (context, _) {
        final radius = BorderRadius.circular(32 * motion.value);
        return ColoredBox(
          color: sidebar,
          child: Stack(
            clipBehavior: Clip.hardEdge,
            fit: StackFit.expand,
            children: [
              Positioned(
                left: 0,
                top: 0,
                bottom: 0,
                width: width,
                child: Offstage(
                  offstage: !exposed,
                  child: ExcludeFocus(
                    excluding: !exposed,
                    child: FocusScope(
                      node: libraryFocus,
                      child: widget.library,
                    ),
                  ),
                ),
              ),
              Transform.translate(
                key: const ValueKey('library-content-plane'),
                offset: Offset(width * motion.value, 0),
                child: ClipRRect(
                  borderRadius: radius,
                  clipBehavior: motion.value == 0 ? Clip.none : Clip.antiAlias,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      ExcludeSemantics(
                        excluding: exposed,
                        child: ExcludeFocus(
                          excluding: exposed,
                          child: IgnorePointer(
                            ignoring: exposed,
                            child: widget.child,
                          ),
                        ),
                      ),
                      if (exposed)
                        RDGestureDetector(
                          label: 'Chiudi menu',
                          onTap: close,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              color: Colors.black.withValues(
                                alpha: .3 * motion.value,
                              ),
                              borderRadius: radius,
                              border: Border.all(
                                color: Colors.white.withValues(alpha: .12),
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        );
      },
    ),
  );
}

class _LibraryDrag extends HorizontalDragGestureRecognizer {
  bool allowAnywhere = false;

  @override
  bool isPointerAllowed(PointerEvent event) =>
      (allowAnywhere || event.localPosition.dx <= 24) &&
      super.isPointerAllowed(event);
}

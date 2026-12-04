import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';

import 'ui.dart' show RoundButton, ScrollEdges;

class ChatScrollController extends ScrollController {
  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _ChatPosition(
    physics: physics,
    context: context,
    oldPosition: oldPosition,
  );

  void followAfterLayout({required double within}) {
    if (positions.length != 1) return;
    final list = position as _ChatPosition;
    if (!list.hasContentDimensions ||
        !list.idle ||
        list.extentAfter >= within) {
      return;
    }
    final pixels = list.pixels, end = list.maxScrollExtent;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (positions.length != 1 ||
          position != list ||
          !list.idle ||
          list.pixels != pixels ||
          list.maxScrollExtent <= end) {
        return;
      }
      list.jumpTo(list.maxScrollExtent);
    });
  }

  /// Puts [target], an item of the list, just below the top edge and below a
  /// header floating over the list.
  void reveal(BuildContext target) {
    final box = target.findRenderObject();
    if (positions.length != 1 || box is! RenderBox || !box.attached) return;
    final viewport = RenderAbstractViewport.maybeOf(box);
    if (viewport == null) return;
    final top =
        viewport.getOffsetToReveal(box, 0).offset -
        12 -
        MediaQuery.paddingOf(target).top;
    jumpTo(top.clamp(0, position.maxScrollExtent).toDouble());
  }
}

class _ChatPosition extends ScrollPositionWithSingleContext {
  _ChatPosition({
    required super.physics,
    required super.context,
    super.oldPosition,
  });

  // isScrollingNotifier alone misses the hold between touch-down and dragging.
  bool get idle => activity is IdleScrollActivity;

  // The keyboard resizes the list: whoever was reading the end keeps it in view.
  @override
  bool correctForNewDimensions(
    ScrollMetrics oldPosition,
    ScrollMetrics newPosition,
  ) {
    if (idle &&
        oldPosition.viewportDimension != newPosition.viewportDimension &&
        oldPosition.extentAfter < 1 &&
        pixels != newPosition.maxScrollExtent) {
      correctPixels(newPosition.maxScrollExtent);
      return false;
    }
    return super.correctForNewDimensions(oldPosition, newPosition);
  }
}

/// Index of the last message written by the user: where the last exchange starts.
int? lastPromptIndex(List<Map<String, dynamic>> messages) {
  for (var i = messages.length - 1; i >= 0; i--) {
    if (messages[i]['role'] == 'user') return i;
  }
  return null;
}

/// Offset at which a chat opens on its last exchange.
///
/// [top] is the offset that puts the prompt at the top edge. A prompt taller
/// than 40% of the screen would hide the answer, so the view then starts where
/// the answer does. The clamp makes an exchange that fits on screen land at
/// the bottom, as a chat without any anchor does.
double landingOffset({
  required double top,
  required double promptHeight,
  required double viewport,
  required double max,
  double gap = 12,
}) {
  final start = promptHeight > viewport * .4 ? top + promptHeight : top;
  return (start - gap).clamp(0, max).toDouble();
}

/// The message list of a chat. When it is built it lands once, hidden, and
/// only then shows: on the start of the last exchange if [anchorIndex] is
/// set, at the bottom otherwise. Afterwards only the keyboard (keeping the end
/// in view) and «Vai in fondo» move the scroll.
class ConversationList extends StatefulWidget {
  const ConversationList({
    super.key,
    required this.controller,
    required this.children,
    this.anchorIndex,
  });
  final ScrollController controller;
  final List<Widget> children;

  /// Index in [children] of the prompt to land on; read only when first built.
  final int? anchorIndex;

  @override
  State<ConversationList> createState() => _ConversationListState();
}

class _ConversationListState extends State<ConversationList> {
  static const _maxJumps = 8;
  // Large enough to keep the whole last exchange built, so the anchor can be
  // measured while at the bottom. Longer than this lands at the bottom.
  static const _landingCache = ScrollCacheExtent.pixels(30000);
  final _anchor = GlobalKey();
  late final int? _anchorIndex = widget.anchorIndex;
  bool _landing = true;
  int _jumps = 0;

  /// Far enough from the end to offer «Vai in fondo»: half a screen.
  final _away = ValueNotifier(false);

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _land());
  }

  void _land() {
    if (!mounted || !_landing) return;
    final controller = widget.controller;
    if (!controller.hasClients || controller.positions.length != 1) {
      return _show();
    }
    final position = controller.position;
    // A lazy list reports a partial extent until laid out: go down until stable.
    if (position.pixels < position.maxScrollExtent - .5 &&
        _jumps++ < _maxJumps) {
      controller.jumpTo(position.maxScrollExtent);
      WidgetsBinding.instance.addPostFrameCallback((_) => _land());
      return;
    }
    final target = _anchorOffset(position);
    if (target != null) controller.jumpTo(target);
    _show();
  }

  double? _anchorOffset(ScrollPosition position) {
    final box = _anchor.currentContext?.findRenderObject();
    if (_anchorIndex == null || box is! RenderBox || !box.hasSize) return null;
    final viewport = RenderAbstractViewport.maybeOf(box);
    if (viewport == null) return null;
    // A translucent header can float over the list; land below it.
    final insets = MediaQuery.paddingOf(context);
    return landingOffset(
      top: viewport.getOffsetToReveal(box, 0).offset,
      promptHeight: box.size.height,
      viewport: position.viewportDimension - insets.bottom - insets.top,
      max: position.maxScrollExtent,
      gap: 12 + insets.top,
    );
  }

  void _show() {
    if (mounted) setState(() => _landing = false);
  }

  bool _track(ScrollMetrics metrics, int depth) {
    if (depth == 0 && metrics.axis == Axis.vertical) {
      _away.value = metrics.extentAfter > metrics.viewportDimension / 2;
    }
    return false;
  }

  Future<void> _toEnd() async {
    final controller = widget.controller;
    if (controller.positions.length != 1) return;
    final position = controller.position;
    if (!MediaQuery.disableAnimationsOf(context)) {
      await position.animateTo(
        position.maxScrollExtent,
        duration: const Duration(milliseconds: 300),
        curve: Curves.easeOutCubic,
      );
    }
    // A lazy list learns its real end only once the last messages are laid out.
    for (var i = 0; i < _maxJumps; i++) {
      if (!mounted ||
          controller.positions.length != 1 ||
          controller.position != position ||
          (position is _ChatPosition && !position.idle) ||
          position.extentAfter < .5) {
        return;
      }
      position.jumpTo(position.maxScrollExtent);
      await WidgetsBinding.instance.endOfFrame;
    }
  }

  @override
  void dispose() {
    _away.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      ScrollEdges(
        child: Opacity(
          opacity: _landing ? 0 : 1,
          child: NotificationListener<Notification>(
            onNotification: (n) => switch (n) {
              ScrollNotification(:final metrics, :final depth) ||
              ScrollMetricsNotification(
                :final metrics,
                :final depth,
              ) => _track(metrics, depth),
              _ => false,
            },
            child: ListView(
              controller: widget.controller,
              keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
              padding: EdgeInsets.fromLTRB(
                20,
                20 + MediaQuery.paddingOf(context).top,
                20,
                16 + MediaQuery.paddingOf(context).bottom,
              ),
              scrollCacheExtent: _landing ? _landingCache : null,
              children: [
                for (var i = 0; i < widget.children.length; i++)
                  i == _anchorIndex
                      ? KeyedSubtree(key: _anchor, child: widget.children[i])
                      : widget.children[i],
              ],
            ),
          ),
        ),
      ),
      if (!_landing)
        Positioned(
          left: 0,
          right: 0,
          bottom: MediaQuery.paddingOf(context).bottom + 8,
          child: ValueListenableBuilder<bool>(
            valueListenable: _away,
            builder: (context, away, _) => AnimatedSwitcher(
              duration: MediaQuery.disableAnimationsOf(context)
                  ? Duration.zero
                  : const Duration(milliseconds: 180),
              switchInCurve: Curves.easeOutCubic,
              switchOutCurve: Curves.easeInCubic,
              transitionBuilder: (child, animation) => FadeTransition(
                opacity: animation,
                child: ScaleTransition(
                  scale: Tween(begin: .85, end: 1.0).animate(animation),
                  child: child,
                ),
              ),
              child: away
                  ? RoundButton(
                      key: const ValueKey('chat-latest'),
                      icon: Icons.arrow_downward_rounded,
                      label: 'Vai in fondo',
                      onPressed: _toEnd,
                    )
                  : const SizedBox.shrink(),
            ),
          ),
        ),
    ],
  );
}

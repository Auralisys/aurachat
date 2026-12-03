import 'package:flutter/material.dart';
import 'package:flutter/cupertino.dart' show CupertinoSwitch;
import 'package:flutter/services.dart';

import 'rd_gesture_detector.dart';

export 'rd_gesture_detector.dart';

class RDControl extends StatelessWidget {
  const RDControl({
    super.key,
    required this.child,
    required this.onTap,
    this.label,
    this.button = true,
    this.nativeFocus = false,
  });
  final Widget child;
  final VoidCallback? onTap;
  final String? label;
  final bool button, nativeFocus;

  @override
  Widget build(BuildContext context) => MergeSemantics(
    child: RDGestureDetector(
      onTap: onTap,
      label: label,
      button: button,
      focusable: !nativeFocus,
      child: ExcludeFocus(
        excluding: !nativeFocus,
        child: IgnorePointer(child: child),
      ),
    ),
  );
}

/// Material supplies layout and disabled styling only; RD owns all activation.
class RDButton extends StatelessWidget {
  const RDButton._({
    super.key,
    required this.onPressed,
    required this.child,
    this.tooltip,
  });

  factory RDButton.text({
    Key? key,
    required VoidCallback? onPressed,
    required Widget child,
    ButtonStyle? style,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    child: TextButton(onPressed: onPressed, style: style, child: child),
  );

  factory RDButton.filled({
    Key? key,
    required VoidCallback? onPressed,
    required Widget child,
    ButtonStyle? style,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    child: FilledButton(onPressed: onPressed, style: style, child: child),
  );

  factory RDButton.outlined({
    Key? key,
    required VoidCallback? onPressed,
    required Widget child,
    ButtonStyle? style,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    child: OutlinedButton(onPressed: onPressed, style: style, child: child),
  );

  factory RDButton.textIcon({
    Key? key,
    required VoidCallback? onPressed,
    required Widget icon,
    required Widget label,
    ButtonStyle? style,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    child: TextButton.icon(
      onPressed: onPressed,
      style: style,
      icon: icon,
      label: label,
    ),
  );

  factory RDButton.outlinedIcon({
    Key? key,
    required VoidCallback? onPressed,
    required Widget icon,
    required Widget label,
    ButtonStyle? style,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    child: OutlinedButton.icon(
      onPressed: onPressed,
      style: style,
      icon: icon,
      label: label,
    ),
  );

  factory RDButton.icon({
    Key? key,
    required VoidCallback? onPressed,
    required Widget icon,
    String? tooltip,
    ButtonStyle? style,
    Color? color,
    double? iconSize,
    EdgeInsetsGeometry? padding,
    BoxConstraints? constraints,
  }) => RDButton._(
    key: key,
    onPressed: onPressed,
    tooltip: tooltip,
    child: IconButton(
      onPressed: onPressed,
      icon: icon,
      style: style,
      color: color,
      iconSize: iconSize,
      padding: padding,
      constraints: constraints,
    ),
  );

  final VoidCallback? onPressed;
  final Widget child;
  final String? tooltip;

  @override
  Widget build(BuildContext context) {
    final control = RDControl(
      key: ValueKey(tooltip),
      onTap: onPressed,
      label: tooltip,
      child: child,
    );
    return tooltip == null
        ? control
        : Tooltip(
            message: tooltip!,
            triggerMode: TooltipTriggerMode.manual,
            excludeFromSemantics: true,
            child: control,
          );
  }
}

class RDSwitchTile extends StatefulWidget {
  const RDSwitchTile({
    super.key,
    required this.title,
    required this.value,
    required this.onChanged,
    this.subtitle,
    this.contentPadding,
  });
  final Widget title;
  final Widget? subtitle;
  final bool value;
  final ValueChanged<bool>? onChanged;
  final EdgeInsetsGeometry? contentPadding;

  @override
  State<RDSwitchTile> createState() => _RDSwitchTileState();
}

class _RDSwitchTileState extends State<RDSwitchTile> {
  double dragged = 0;

  @override
  Widget build(BuildContext context) => GestureDetector(
    onHorizontalDragStart: widget.onChanged == null ? null : (_) => dragged = 0,
    onHorizontalDragUpdate: widget.onChanged == null
        ? null
        : (event) => dragged += event.primaryDelta!,
    onHorizontalDragEnd: widget.onChanged == null
        ? null
        : (_) {
            final next = Directionality.of(context) == TextDirection.ltr
                ? dragged > 0
                : dragged < 0;
            if (dragged.abs() >= 12 && next != widget.value) {
              HapticFeedback.selectionClick();
              widget.onChanged!(next);
            }
          },
    child: RDControl(
      button: false,
      onTap: widget.onChanged == null
          ? null
          : () => widget.onChanged!(!widget.value),
      child: MergeSemantics(
        child: ListTile(
          title: widget.title,
          subtitle: widget.subtitle,
          contentPadding: widget.contentPadding,
          trailing: CupertinoSwitch(
            value: widget.value,
            onChanged: widget.onChanged,
          ),
        ),
      ),
    ),
  );
}

class RDTile extends StatelessWidget {
  const RDTile({
    super.key,
    required this.title,
    this.subtitle,
    this.leading,
    this.trailing,
    this.onTap,
    this.enabled = true,
    this.selected = false,
    this.dense,
    this.contentPadding,
    this.minTileHeight,
    this.minLeadingWidth,
    this.horizontalTitleGap,
    this.shape,
    this.selectedColor,
    this.selectedTileColor,
  });
  final Widget title;
  final Widget? subtitle, leading, trailing;
  final VoidCallback? onTap;
  final bool enabled, selected;
  final bool? dense;
  final EdgeInsetsGeometry? contentPadding;
  final double? minTileHeight, minLeadingWidth, horizontalTitleGap;
  final ShapeBorder? shape;
  final Color? selectedColor, selectedTileColor;

  @override
  Widget build(BuildContext context) {
    final tile = ListTile(
      title: title,
      subtitle: subtitle,
      leading: leading,
      trailing: trailing,
      enabled: enabled,
      selected: selected,
      dense: dense,
      contentPadding: contentPadding,
      minTileHeight: minTileHeight,
      minLeadingWidth: minLeadingWidth,
      horizontalTitleGap: horizontalTitleGap,
      shape: shape,
      selectedColor: selectedColor,
      selectedTileColor: selectedTileColor,
    );
    return onTap == null
        ? tile
        : RDGestureDetector(onTap: enabled ? onTap : null, child: tile);
  }
}

class RDDisclosure extends StatefulWidget {
  const RDDisclosure({
    super.key,
    required this.title,
    required this.children,
    this.subtitle,
    this.leading,
    this.initiallyExpanded = false,
    this.tilePadding,
    this.childrenPadding = EdgeInsets.zero,
    this.minTileHeight,
  });
  final Widget title;
  final Widget? subtitle, leading;
  final List<Widget> children;
  final bool initiallyExpanded;
  final EdgeInsetsGeometry? tilePadding;
  final EdgeInsetsGeometry childrenPadding;
  final double? minTileHeight;

  @override
  State<RDDisclosure> createState() => _RDDisclosureState();
}

class _RDDisclosureState extends State<RDDisclosure>
    with SingleTickerProviderStateMixin {
  late bool open = widget.initiallyExpanded;
  bool restored = false;
  late final motion = AnimationController(
    vsync: this,
    value: open ? 1 : 0,
    duration: const Duration(milliseconds: 200),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!restored) {
      open = PageStorage.maybeOf(context)?.readState(context) as bool? ?? open;
      motion.value = open ? 1 : 0;
      restored = true;
    }
  }

  @override
  void dispose() {
    motion.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final duration = MediaQuery.disableAnimationsOf(context)
        ? Duration.zero
        : const Duration(milliseconds: 200);
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Semantics(
          expanded: open,
          child: RDTile(
            title: widget.title,
            subtitle: widget.subtitle,
            leading: widget.leading,
            contentPadding: widget.tilePadding,
            minTileHeight: widget.minTileHeight,
            trailing: AnimatedRotation(
              turns: open ? .5 : 0,
              duration: duration,
              child: const Icon(Icons.expand_more_rounded),
            ),
            onTap: () {
              setState(() => open = !open);
              PageStorage.maybeOf(context)?.writeState(context, open);
              motion.duration = duration;
              if (open) {
                motion.forward();
              } else {
                motion.reverse();
              }
            },
          ),
        ),
        AnimatedBuilder(
          animation: motion,
          builder: (context, _) => SizeTransition(
            sizeFactor: motion,
            alignment: Alignment.topCenter,
            child: open || !motion.isDismissed
                ? Padding(
                    padding: widget.childrenPadding,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: widget.children,
                    ),
                  )
                : const SizedBox(width: double.infinity),
          ),
        ),
      ],
    );
  }
}

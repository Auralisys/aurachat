import 'dart:async';
import 'dart:ui' show ImageFilter;

import 'package:flutter/material.dart';

import 'agent_avatar.dart';
import 'aura_icons.dart';
import 'history_v3.dart' show agentChat;

// Shared with the flat shell in desktop/ui/styles.css.
const ink = Color(0xff08080a),
    panel = Color(0xff242327),
    bubble = Color(0xff2a1458),
    sidebar = Color(0xff101012),
    input = Color(0xff333038),
    violet = Color(0xff8b3fe0),
    orchid = Color(0xffbb93fb),
    textColor = Color(0xfff5f0ff),
    muted = Color(0xffb4aebd),
    // Prototype --hi and --t3: disabled send disc and its glyph.
    raised = Color(
      0xff3a3542,
    ),
    faint = Color(0xff9d97a6);

ThemeData auraTheme() => ThemeData(
  useMaterial3: true,
  brightness: Brightness.dark,
  scaffoldBackgroundColor: ink,
  colorScheme: const ColorScheme.dark(
    primary: orchid,
    secondary: violet,
    surface: panel,
    onSurface: textColor,
    onSurfaceVariant: muted,
    // Unset, both fall back to onSurface: dividers and outlined buttons would
    // draw near-white hairlines.
    outline: Color(0xff7a7484),
    outlineVariant: Color(0xff45404d),
  ),
  textTheme: const TextTheme(
    bodyLarge: TextStyle(fontSize: 16, height: 1.5, color: textColor),
    bodyMedium: TextStyle(fontSize: 15, height: 1.5, color: textColor),
    titleMedium: TextStyle(
      fontSize: 17,
      height: 1.25,
      letterSpacing: -.2,
      fontWeight: FontWeight.w600,
    ),
  ),
  appBarTheme: const AppBarTheme(
    backgroundColor: ink,
    foregroundColor: textColor,
    surfaceTintColor: Colors.transparent,
    elevation: 0,
    scrolledUnderElevation: 0,
    centerTitle: true,
  ),
  iconButtonTheme: IconButtonThemeData(
    style: IconButton.styleFrom(
      minimumSize: const Size(48, 48),
      tapTargetSize: MaterialTapTargetSize.padded,
      foregroundColor: muted,
    ),
  ),
  listTileTheme: const ListTileThemeData(
    minTileHeight: 52,
    iconColor: muted,
    textColor: textColor,
  ),
  dividerColor: muted.withValues(alpha: .12),
  splashFactory: InkSparkle.splashFactory,
  bottomSheetTheme: BottomSheetThemeData(
    backgroundColor: panel,
    surfaceTintColor: Colors.transparent,
    dragHandleColor: muted.withValues(alpha: .45),
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(28)),
    ),
  ),
  // Material defaults are 4 px corners and hairlines: soften every overlay to
  // the radii of the composer and the sheets.
  popupMenuTheme: const PopupMenuThemeData(
    color: panel,
    surfaceTintColor: Colors.transparent,
    elevation: 8,
    shadowColor: Colors.black54,
    menuPadding: EdgeInsets.symmetric(vertical: 6),
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(16)),
      side: BorderSide(color: Color(0xff45404d)),
    ),
  ),
  tooltipTheme: const TooltipThemeData(
    padding: EdgeInsets.symmetric(horizontal: 10, vertical: 6),
    decoration: BoxDecoration(
      color: textColor,
      borderRadius: BorderRadius.all(Radius.circular(10)),
    ),
    textStyle: TextStyle(
      fontSize: 12,
      height: 1.3,
      fontWeight: FontWeight.w500,
      color: ink,
    ),
  ),
  snackBarTheme: const SnackBarThemeData(
    behavior: SnackBarBehavior.floating,
    backgroundColor: input,
    actionTextColor: orchid,
    elevation: 6,
    contentTextStyle: TextStyle(fontSize: 14, height: 1.4, color: textColor),
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(16)),
    ),
  ),
  dialogTheme: const DialogThemeData(
    backgroundColor: panel,
    surfaceTintColor: Colors.transparent,
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(28)),
    ),
  ),
  checkboxTheme: const CheckboxThemeData(
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(5)),
    ),
  ),
  // Rounded ends for loading bars and spinners, like the rest of the shell.
  progressIndicatorTheme: const ProgressIndicatorThemeData(
    linearTrackColor: Color(0xff45404d),
    borderRadius: BorderRadius.all(Radius.circular(4)),
    strokeCap: StrokeCap.round,
  ),
  expansionTileTheme: const ExpansionTileThemeData(
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(14)),
    ),
    collapsedShape: RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(14)),
    ),
  ),
  inputDecorationTheme: InputDecorationTheme(
    filled: true,
    fillColor: panel,
    hintStyle: const TextStyle(color: muted),
    border: OutlineInputBorder(
      borderRadius: BorderRadius.circular(20),
      borderSide: BorderSide.none,
    ),
    contentPadding: const EdgeInsets.all(18),
  ),
  filledButtonTheme: FilledButtonThemeData(
    style: FilledButton.styleFrom(
      backgroundColor: violet,
      foregroundColor: Colors.white,
      minimumSize: const Size(48, 52),
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(26)),
    ),
  ),
);

/// Floating control material; keep message content opaque.
class GlassSurface extends StatelessWidget {
  const GlassSurface({
    super.key,
    required this.child,
    this.borderRadius = const BorderRadius.all(Radius.circular(999)),
    this.emphasized = false,
  });

  final Widget child;
  final BorderRadius borderRadius;
  final bool emphasized;

  @override
  Widget build(BuildContext context) {
    final opaque =
        MediaQuery.highContrastOf(context) ||
        MediaQuery.accessibleNavigationOf(context);
    if (opaque) {
      return ClipRRect(
        borderRadius: borderRadius,
        child: DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: borderRadius,
            color: emphasized ? bubble : panel,
            border: Border.all(
              color: (emphasized ? orchid : textColor).withValues(alpha: .7),
            ),
          ),
          child: Material(type: MaterialType.transparency, child: child),
        ),
      );
    }
    // iOS dark material: the blurred backdrop is darkened and saturated, not
    // covered, so the colour of what passes under still shows through; a
    // half-strength grey and a hairline rim lit from above sit on top.
    return ClipRRect(
      borderRadius: borderRadius,
      child: BackdropFilter(
        filter: _material,
        child: CustomPaint(
          foregroundPainter: _SpecularRim(
            borderRadius,
            emphasized ? orchid : Colors.white,
          ),
          child: ColoredBox(
            color: (emphasized ? bubble : glass).withValues(alpha: .5),
            child: Material(type: MaterialType.transparency, child: child),
          ),
        ),
      ),
    );
  }
}

/// iOS dark-material grey (systemGray3 dark).
const glass = Color(0xff48484a);

// Dimming to 22% keeps muted text above 4.5:1 even over a white backdrop.
final _material = ImageFilter.compose(
  outer: ColorFilter.matrix(_saturateDim(1.8, .22)),
  inner: ImageFilter.blur(sigmaX: 30, sigmaY: 30),
);

List<double> _saturateDim(double saturation, double scale) {
  const luma = [.2126, .7152, .0722];
  return [
    for (var row = 0; row < 3; row++) ...[
      for (var col = 0; col < 3; col++)
        scale * (luma[col] * (1 - saturation) + (row == col ? saturation : 0)),
      0,
      0,
    ],
    0,
    0,
    0,
    1,
    0,
  ];
}

/// iOS scroll edge effect: content blurs and dims progressively where it
/// passes under a floating header (top inset) or composer (bottom inset).
class ScrollEdges extends StatelessWidget {
  const ScrollEdges({super.key, required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final insets = MediaQuery.paddingOf(context);
    if (MediaQuery.highContrastOf(context) ||
        MediaQuery.accessibleNavigationOf(context) ||
        insets.top + insets.bottom == 0) {
      return child;
    }
    return Stack(
      children: [
        child,
        if (insets.top > 0)
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            height: insets.top,
            child: const _EdgeBlur(top: true),
          ),
        if (insets.bottom > 0)
          Positioned(
            bottom: 0,
            left: 0,
            right: 0,
            height: insets.bottom,
            child: const _EdgeBlur(top: false),
          ),
      ],
    );
  }
}

class _EdgeBlur extends StatelessWidget {
  const _EdgeBlur({required this.top});
  final bool top;

  @override
  Widget build(BuildContext context) {
    final edge = top ? Alignment.topCenter : Alignment.bottomCenter;
    final inner = top ? Alignment.bottomCenter : Alignment.topCenter;
    return IgnorePointer(
      child: Stack(
        fit: StackFit.expand,
        children: [
          // Two nested bands approximate a blur that grows toward the edge.
          // A light outer band keeps the sharp-to-blurred seam invisible.
          for (final (extent, sigma) in const [(1.0, 1.2), (.6, 6.0)])
            Align(
              alignment: edge,
              child: FractionallySizedBox(
                widthFactor: 1,
                heightFactor: extent,
                child: ClipRect(
                  child: BackdropFilter(
                    filter: ImageFilter.blur(sigmaX: sigma, sigmaY: sigma),
                    child: const SizedBox.expand(),
                  ),
                ),
              ),
            ),
          DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: edge,
                end: inner,
                colors: [
                  ink.withValues(alpha: .82),
                  ink.withValues(alpha: .4),
                  ink.withValues(alpha: 0),
                ],
                stops: const [0, .55, 1],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _SpecularRim extends CustomPainter {
  const _SpecularRim(this.radius, this.light);
  final BorderRadius radius;
  final Color light;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    canvas.drawRRect(
      radius.toRRect(rect).deflate(.5),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            light.withValues(alpha: .24),
            light.withValues(alpha: .04),
            light.withValues(alpha: .09),
          ],
          stops: const [0, .55, 1],
        ).createShader(rect),
    );
  }

  @override
  bool shouldRepaint(_SpecularRim old) =>
      old.radius != radius || old.light != light;
}

ButtonStyle glassButtonStyle() =>
    TextButton.styleFrom(
      foregroundColor: textColor,
      disabledForegroundColor: muted.withValues(alpha: .6),
      backgroundColor: Colors.transparent,
      minimumSize: const Size(48, 48),
      shape: const StadiumBorder(),
    ).copyWith(
      overlayColor: WidgetStateProperty.resolveWith((states) {
        if (states.contains(WidgetState.pressed)) {
          return textColor.withValues(alpha: .08);
        }
        if (states.contains(WidgetState.focused) ||
            states.contains(WidgetState.hovered)) {
          return textColor.withValues(alpha: .05);
        }
        return Colors.transparent;
      }),
      side: WidgetStateProperty.resolveWith(
        (states) => states.contains(WidgetState.focused)
            ? const BorderSide(color: orchid, width: 2)
            : BorderSide.none,
      ),
    );

class RoundButton extends StatelessWidget {
  const RoundButton({
    super.key,
    required this.icon,
    required this.label,
    this.glyph,
    this.onPressed,
    this.compact = false,
  });
  final IconData icon;
  final Widget? glyph;
  final String label;
  final VoidCallback? onPressed;
  final bool compact;
  @override
  Widget build(BuildContext context) => Center(
    widthFactor: 1,
    heightFactor: 1,
    child: SizedBox.square(
      dimension: 48,
      child: Stack(
        alignment: Alignment.center,
        children: [
          Positioned.fill(
            left: compact ? 4 : 0,
            top: compact ? 4 : 0,
            right: compact ? 4 : 0,
            bottom: compact ? 4 : 0,
            child: const GlassSurface(child: SizedBox.expand()),
          ),
          IconButton(
            tooltip: label,
            onPressed: onPressed,
            style: glassButtonStyle().copyWith(
              fixedSize: const WidgetStatePropertyAll(Size.square(48)),
              padding: const WidgetStatePropertyAll(EdgeInsets.zero),
              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              shape: const WidgetStatePropertyAll(CircleBorder()),
            ),
            icon: glyph ?? Icon(icon, size: compact ? 20 : 22),
          ),
        ],
      ),
    ),
  );
}

/// Composer control: plain by default; [_ComposerButton.disc] is the white
/// 40 px disc (48 px target) of send, stop and dictation confirm.
class _ComposerButton extends StatelessWidget {
  const _ComposerButton({
    super.key,
    required this.icon,
    required this.label,
    this.onPressed,
    this.glyph,
    this.size = 20,
  }) : foregroundColor = textColor,
       backgroundColor = Colors.transparent;

  const _ComposerButton.disc({
    required this.icon,
    required this.label,
    this.onPressed,
    this.size = 20,
  }) : glyph = null,
       foregroundColor = ink,
       backgroundColor = textColor;

  final IconData icon;
  final String label;
  final VoidCallback? onPressed;
  final Widget? glyph;
  final double size;
  final Color foregroundColor, backgroundColor;

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: label,
    onPressed: onPressed,
    style: IconButton.styleFrom(
      foregroundColor: foregroundColor,
      backgroundColor: backgroundColor,
      disabledForegroundColor: backgroundColor == Colors.transparent
          ? muted.withValues(alpha: .6)
          : faint,
      disabledBackgroundColor: backgroundColor == Colors.transparent
          ? Colors.transparent
          : raised,
      minimumSize: const Size.square(40),
      fixedSize: const Size.square(40),
      padding: EdgeInsets.zero,
      visualDensity: VisualDensity.standard,
      tapTargetSize: MaterialTapTargetSize.padded,
      shape: const CircleBorder(),
    ),
    icon: glyph ?? Icon(icon, size: size),
  );
}

class ComposerChoice {
  const ComposerChoice({
    required this.value,
    required this.label,
    this.description,
    this.enabled = true,
  });
  final String value, label;
  final String? description;
  final bool enabled;
}

/// Icon that opens a compact purple menu instead of a full-width sheet.
class ComposerDropdown extends StatefulWidget {
  const ComposerDropdown({
    super.key,
    required this.icon,
    required this.label,
    required this.choices,
    required this.onSelected,
    this.selected,
    this.enabled = true,
    this.chip,
    this.onDisabledTap,
  });
  final IconData icon;
  final String label;
  final List<ComposerChoice> choices;
  final ValueChanged<String> onSelected;
  final String? selected;
  final bool enabled;

  /// Text of the chip variant (the composer's top chips); null keeps the
  /// icon button.
  final String? chip;

  /// Chip only: tap while disabled, e.g. to explain why it is locked.
  final VoidCallback? onDisabledTap;
  @override
  State<ComposerDropdown> createState() => _ComposerDropdownState();
}

class _ComposerDropdownState extends State<ComposerDropdown> {
  final controller = MenuController();
  final anchorKey = GlobalKey();

  /// Opens the menu centred in the viewport with 20 px side margins, instead
  /// of hanging off the icon's edge.
  void toggleMenu(double width) {
    if (controller.isOpen) {
      controller.close();
      return;
    }
    final box = anchorKey.currentContext?.findRenderObject() as RenderBox?;
    final origin = box?.localToGlobal(Offset.zero) ?? Offset.zero;
    final screen = MediaQuery.sizeOf(context).width;
    final left = (screen - width) / 2;
    controller.open(
      position: Offset(left - origin.dx, (box?.size.height ?? 40) + 8),
    );
  }

  @override
  Widget build(BuildContext context) {
    final width = (MediaQuery.sizeOf(context).width - 40).clamp(220.0, 480.0);
    return MenuAnchor(
      controller: controller,
      style: MenuStyle(
        backgroundColor: const WidgetStatePropertyAll(panel),
        surfaceTintColor: const WidgetStatePropertyAll(Colors.transparent),
        shadowColor: const WidgetStatePropertyAll(Colors.black54),
        elevation: const WidgetStatePropertyAll(16),
        padding: const WidgetStatePropertyAll(EdgeInsets.all(6)),
        minimumSize: WidgetStatePropertyAll(Size(width, 0)),
        maximumSize: WidgetStatePropertyAll(Size(width, double.infinity)),
        shape: WidgetStatePropertyAll(
          RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(18),
            side: BorderSide(color: violet.withValues(alpha: .5)),
          ),
        ),
      ),
      menuChildren: [
        for (final choice in widget.choices)
          SizedBox(
            width: width - 12,
            child: MenuItemButton(
              onPressed: choice.enabled
                  ? () {
                      controller.close();
                      widget.onSelected(choice.value);
                    }
                  : null,
              style: MenuItemButton.styleFrom(
                foregroundColor: textColor,
                backgroundColor: choice.value == widget.selected
                    ? violet.withValues(alpha: .22)
                    : Colors.transparent,
                disabledForegroundColor: muted.withValues(alpha: .45),
                minimumSize: const Size.fromHeight(48),
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 8,
                ),
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(12),
                ),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          choice.label,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 14,
                            height: 1.3,
                            fontWeight: choice.value == widget.selected
                                ? FontWeight.w600
                                : FontWeight.w500,
                          ),
                        ),
                        if (choice.description != null)
                          Padding(
                            padding: const EdgeInsets.only(top: 2),
                            child: Text(
                              choice.description!,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontSize: 12,
                                height: 1.3,
                                color: muted,
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),
                  if (choice.value == widget.selected)
                    const Icon(Icons.check_rounded, size: 18, color: orchid),
                ],
              ),
            ),
          ),
      ],
      builder: (context, controller, child) => widget.chip != null
          ? ComposerChip(
              key: anchorKey,
              icon: widget.icon,
              label: widget.chip!,
              semanticsLabel: widget.label,
              enabled: widget.enabled && widget.choices.isNotEmpty,
              onTap: widget.enabled && widget.choices.isNotEmpty
                  ? () => toggleMenu(width)
                  : widget.onDisabledTap,
            )
          : _ComposerButton(
              key: anchorKey,
              label: widget.label,
              onPressed: widget.enabled && widget.choices.isNotEmpty
                  ? () => toggleMenu(width)
                  : null,
              icon: widget.icon,
            ),
    );
  }
}

/// A pill of the composer's top row (`.cmp-top .chip`): 40 px tall inside a
/// 48 px target.
class ComposerChip extends StatelessWidget {
  const ComposerChip({
    super.key,
    required this.label,
    this.icon,
    this.leading,
    this.semanticsLabel,
    this.enabled = true,
    this.onTap,
  });
  final String label;
  final IconData? icon;
  final Widget? leading;
  final String? semanticsLabel;
  final bool enabled;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    enabled: enabled,
    label: semanticsLabel ?? label,
    excludeSemantics: true,
    onTap: onTap,
    child: InkWell(
      onTap: onTap,
      customBorder: const StadiumBorder(),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Container(
          height: 40,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: panel,
            borderRadius: BorderRadius.circular(20),
          ),
          child: Opacity(
            opacity: enabled ? 1 : .6,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (leading != null)
                  leading!
                else if (icon != null)
                  Icon(icon, size: 18, color: muted),
                const SizedBox(width: 6),
                Flexible(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w500,
                      color: textColor,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    ),
  );
}

/// Project (new chats only), permissions and model above the composer, so a
/// new chat starts from the chosen ones. Permissions lock during a turn.
class ComposerTopChips extends StatelessWidget {
  const ComposerTopChips({
    super.key,
    required this.isNew,
    required this.projectLabel,
    required this.deviceOnline,
    required this.onProject,
    required this.permissionMode,
    required this.permissionLabel,
    required this.permissions,
    required this.onPermissionSelected,
    required this.locked,
    required this.onLocked,
    required this.modelName,
    required this.models,
    required this.selectedModel,
    required this.onModelSelected,
    required this.modelEnabled,
  });
  final bool isNew, deviceOnline, locked, modelEnabled;
  final String projectLabel, permissionLabel, modelName;
  final String? permissionMode, selectedModel;
  final List<ComposerChoice> permissions, models;
  final VoidCallback onProject, onLocked;
  final ValueChanged<String> onPermissionSelected, onModelSelected;

  static String permissionShort(String? mode) => switch (mode) {
    'ask' => 'Richiedi',
    'auto' => 'Per me',
    'full' => 'Completo',
    _ => 'Permessi',
  };

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 4),
    child: Wrap(
      key: const ValueKey('composer-top'),
      spacing: 8,
      children: [
        if (isNew)
          ComposerChip(
            key: const ValueKey('composer-project'),
            label: projectLabel,
            semanticsLabel:
                'Progetto $projectLabel${deviceOnline ? '' : ', PC non raggiungibile'}',
            leading: Container(
              width: 9,
              height: 9,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: deviceOnline ? const Color(0xff38c49b) : muted,
              ),
            ),
            onTap: onProject,
          ),
        ComposerDropdown(
          key: const ValueKey('composer-permissions'),
          icon: locked
              ? Icons.lock_outline_rounded
              : permissionMode == 'full'
              ? Icons.warning_amber_rounded
              : Icons.shield_outlined,
          label: locked
              ? 'Permessi: $permissionLabel, non modificabili mentre l’agente lavora'
              : 'Permessi: $permissionLabel',
          chip: permissionShort(permissionMode),
          choices: permissions,
          selected: permissionMode,
          enabled: !locked,
          onDisabledTap: locked ? onLocked : null,
          onSelected: onPermissionSelected,
        ),
        ComposerDropdown(
          key: const ValueKey('composer-model'),
          icon: Icons.auto_awesome_rounded,
          label: 'Modello: $modelName',
          chip: modelName,
          choices: models,
          selected: selectedModel,
          enabled: modelEnabled,
          onSelected: onModelSelected,
        ),
      ],
    ),
  );
}

class AuraComposer extends StatelessWidget {
  const AuraComposer({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.online,
    required this.busy,
    required this.onSend,
    required this.onStop,
    required this.onAttach,
    this.attachments,
    this.hasAttachments = false,
    this.preparing = false,
    this.modelName = 'Modello',
    this.permissionLabel = 'Permessi progetto',
    this.models = const [],
    this.selectedModel,
    this.onModelSelected,
    this.permissions = const [],
    this.selectedPermission,
    this.onPermissionSelected,
    this.showMic = true,
    this.micActive = false,
    this.micBusy = false,
    this.onMic,
    this.onMicCancel,
    this.allowQueue = false,
    this.showControls = true,
    this.compact = false,
    this.micLevels,
  });
  final TextEditingController controller;
  final FocusNode focusNode;
  final bool online, busy, allowQueue, showMic, micActive, micBusy;

  /// False when [ComposerTopChips] shows permissions and model instead.
  final bool showControls;
  final bool compact;
  final Stream<double>? micLevels;

  /// Draft attachments, shown above the text; [preparing] while images are
  /// still being resized, which holds sending back.
  final Widget? attachments;
  final bool hasAttachments, preparing;
  final String modelName, permissionLabel;
  final List<ComposerChoice> models, permissions;
  final String? selectedModel, selectedPermission;
  final VoidCallback onSend, onStop, onAttach;

  /// While [micActive], ✓ calls [onMic] (transcript into the draft, no send)
  /// and X calls [onMicCancel] (recording discarded).
  final VoidCallback? onMic, onMicCancel;
  final ValueChanged<String>? onModelSelected, onPermissionSelected;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([controller, focusNode]),
    builder: (context, _) {
      final ready =
          online &&
          !preparing &&
          (controller.text.trim().isNotEmpty || hasAttachments);
      final send = _ComposerButton.disc(
        label: micBusy
            ? 'Trascrizione in corso'
            : preparing
            ? 'Preparazione immagini…'
            : busy
            ? 'Invia in coda'
            : 'Invia messaggio',
        onPressed: micBusy
            ? null
            : busy
            ? (allowQueue && ready ? onSend : null)
            : ready
            ? onSend
            : null,
        icon: Icons.arrow_upward_rounded,
      );
      final stop = _ComposerButton.disc(
        label: 'Interrompi risposta',
        onPressed: onStop,
        icon: Icons.stop_rounded,
      );
      final attach = _ComposerButton(
        label: 'Allega',
        onPressed: onAttach,
        icon: Icons.add_rounded,
        size: 25,
      );
      final mic = _ComposerButton(
        label: micBusy ? 'Trascrizione in corso' : 'Dettatura',
        onPressed: micBusy ? null : onMic,
        icon: Icons.mic_none_rounded,
        size: 24,
        glyph: micBusy
            ? const SizedBox.square(
                dimension: 16,
                child: CircularProgressIndicator(strokeWidth: 2),
              )
            : null,
      );
      return GlassSurface(
        borderRadius: BorderRadius.circular(28),
        child: AnimatedContainer(
          duration: MediaQuery.disableAnimationsOf(context)
              ? Duration.zero
              : const Duration(milliseconds: 180),
          curve: Curves.easeOutCubic,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(28),
            border: Border.all(
              color: focusNode.hasFocus
                  ? orchid.withValues(alpha: .32)
                  : Colors.transparent,
            ),
          ),
          padding: const EdgeInsets.all(4),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ?attachments,
              // Dictation replaces the text row and the toolbar, as in the
              // prototype; the draft text is kept and the transcript added.
              if (micActive)
                ConstrainedBox(
                  key: const ValueKey('composer-dictation'),
                  constraints: const BoxConstraints(minHeight: 48),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 2),
                    child: Row(
                      children: [
                        _ComposerButton(
                          label: 'Annulla la dettatura',
                          onPressed: onMicCancel,
                          icon: Icons.close_rounded,
                          size: 22,
                        ),
                        Expanded(child: DictationWave(levels: micLevels)),
                        _ComposerButton.disc(
                          label: 'Usa il testo detto',
                          onPressed: onMic,
                          icon: Icons.check_rounded,
                          size: 22,
                        ),
                      ],
                    ),
                  ),
                ),
              Offstage(
                offstage: micActive,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        if (compact) attach,
                        Expanded(
                          key: const ValueKey('composer-editor'),
                          child: TextField(
                            key: const ValueKey('chat-composer'),
                            controller: controller,
                            focusNode: focusNode,
                            minLines: 1,
                            maxLines: compact ? 1 : 4,
                            maxLength: 25000,
                            textCapitalization: TextCapitalization.sentences,
                            keyboardType: TextInputType.multiline,
                            cursorColor: orchid,
                            style: const TextStyle(fontSize: 16, height: 1.4),
                            decoration: InputDecoration(
                              hintText: busy
                                  ? 'Aggiungi un messaggio'
                                  : 'Chiedi ad AuraChat',
                              counterText: '',
                              filled: false,
                              border: InputBorder.none,
                              enabledBorder: InputBorder.none,
                              focusedBorder: InputBorder.none,
                              isDense: compact,
                              contentPadding: compact
                                  ? const EdgeInsets.symmetric(
                                      vertical: 10,
                                      horizontal: 3,
                                    )
                                  : const EdgeInsets.fromLTRB(14, 10, 14, 2),
                            ),
                            onTapOutside: (_) => focusNode.unfocus(),
                          ),
                        ),
                        if (compact && showMic) mic,
                        if (compact && busy) stop,
                        if (compact &&
                            (ready && (!busy || allowQueue) ||
                                !showMic && !busy))
                          send,
                      ],
                    ),
                    // Wrap the two groups only when stop + queued send cannot fit.
                    if (!compact)
                      Wrap(
                        key: const ValueKey('composer-toolbar'),
                        alignment: WrapAlignment.spaceBetween,
                        runAlignment: WrapAlignment.end,
                        spacing: 8,
                        runSpacing: 4,
                        children: [
                          Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              attach,
                              if (showControls)
                                ComposerDropdown(
                                  key: const ValueKey('composer-permissions'),
                                  icon: Icons.shield_outlined,
                                  label: permissionLabel,
                                  choices: permissions,
                                  selected: selectedPermission,
                                  enabled: !busy,
                                  onSelected: (value) =>
                                      onPermissionSelected?.call(value),
                                ),
                            ],
                          ),
                          Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              if (showControls)
                                ComposerDropdown(
                                  key: const ValueKey('composer-model'),
                                  icon: Icons.auto_awesome_rounded,
                                  label: 'Modello: $modelName',
                                  choices: models,
                                  selected: selectedModel,
                                  enabled: online && !busy,
                                  onSelected: (value) =>
                                      onModelSelected?.call(value),
                                ),
                              if (showMic) mic,
                              // Stop stays available while a draft is ready to queue.
                              if (busy) ...[
                                stop,
                                if (allowQueue && ready) send,
                              ] else
                                send,
                            ],
                          ),
                        ],
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}

/// A short history of microphone levels in dBFS, never the recorded audio.
class DictationWave extends StatefulWidget {
  const DictationWave({super.key, this.levels});
  final Stream<double>? levels;

  @override
  State<DictationWave> createState() => _DictationWaveState();
}

class _DictationWaveState extends State<DictationWave> {
  final samples = <double>[];
  StreamSubscription<double>? subscription;

  @override
  void initState() {
    super.initState();
    listen();
  }

  @override
  void didUpdateWidget(DictationWave oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.levels != oldWidget.levels) listen();
  }

  void listen() {
    subscription?.cancel();
    samples.clear();
    subscription = widget.levels?.listen((db) {
      if (!mounted || !db.isFinite || MediaQuery.disableAnimationsOf(context)) {
        return;
      }
      setState(() {
        if (samples.length == _WavePainter.bars) samples.removeAt(0);
        samples.add(((db + 55) / 55).clamp(0, 1));
      });
    });
  }

  @override
  void dispose() {
    subscription?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    liveRegion: true,
    label: 'Sto ascoltando',
    child: SizedBox(
      height: 32,
      child: CustomPaint(
        size: Size.infinite,
        painter: _WavePainter(
          MediaQuery.disableAnimationsOf(context) ? const [] : List.of(samples),
        ),
      ),
    ),
  );
}

class _WavePainter extends CustomPainter {
  _WavePainter(this.levels);
  final List<double> levels;
  static const bars = 36;

  @override
  void paint(Canvas canvas, Size size) {
    final width = ((size.width - (bars - 1) * 2) / bars).clamp(1.0, 4.0);
    final step = (size.width - width) / (bars - 1);
    final paint = Paint()..color = textColor;
    for (var k = 0; k < bars; k++) {
      final index = k - (bars - levels.length);
      final height = 3.0 + (index < 0 ? 0.0 : levels[index]) * 25;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromCenter(
            center: Offset(k * step + width / 2, size.height / 2),
            width: width,
            height: height,
          ),
          const Radius.circular(2),
        ),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_WavePainter old) => old.levels != levels;
}

/// Two compact lines for the navigation bar: chat title above, project and PC
/// below, with a status dot for the selected desktop.
class ChatContextLabel extends StatelessWidget {
  const ChatContextLabel({
    super.key,
    this.project,
    this.pc,
    required this.online,
    this.onTap,
    this.tooltip = 'Cambia PC',
  });
  final String? project, pc;
  final bool online;
  final VoidCallback? onTap;
  final String tooltip;
  @override
  Widget build(BuildContext context) {
    final projectName = project?.trim() ?? '';
    final pcName = (pc?.trim().isNotEmpty ?? false) ? pc!.trim() : 'Nessun PC';
    const style = TextStyle(
      fontSize: 12,
      height: 1.2,
      fontWeight: FontWeight.w500,
      color: muted,
    );
    final label = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (projectName.isNotEmpty) ...[
          Flexible(
            child: Text(
              projectName,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: style,
            ),
          ),
          const Text(' • ', style: style),
        ],
        Container(
          width: 6,
          height: 6,
          decoration: BoxDecoration(
            color: online ? const Color(0xff38c49b) : muted,
            shape: BoxShape.circle,
          ),
        ),
        const SizedBox(width: 4),
        Flexible(
          child: Text(
            pcName,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: style,
          ),
        ),
        if (onTap != null) ...[
          const SizedBox(width: 2),
          const Icon(Icons.keyboard_arrow_down_rounded, size: 14, color: muted),
        ],
      ],
    );
    return Semantics(
      label: [
        if (projectName.isNotEmpty) projectName,
        '$pcName, ${online ? 'collegato' : 'non raggiungibile'}',
      ].join(', '),
      button: onTap != null,
      hint: onTap == null ? null : tooltip,
      onTap: onTap,
      excludeSemantics: true,
      child: onTap == null
          ? label
          : Tooltip(
              message: tooltip,
              child: InkWell(
                onTap: onTap,
                borderRadius: BorderRadius.circular(8),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 5,
                    vertical: 1,
                  ),
                  child: label,
                ),
              ),
            ),
    );
  }
}

enum LibraryScope {
  all('Tutti'),
  chats('Chat'),
  projects('Progetti'),
  agents('Super agents');

  const LibraryScope(this.label);
  final String label;
}

class LibrarySearch extends StatefulWidget {
  const LibrarySearch({super.key, required this.results});
  final Widget Function(String, LibraryScope) results;
  @override
  State<LibrarySearch> createState() => _LibrarySearchState();
}

class _LibrarySearchState extends State<LibrarySearch> {
  final input = TextEditingController();
  var scope = LibraryScope.all;
  @override
  void dispose() {
    input.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  for (final option in LibraryScope.values)
                    Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: ChoiceChip(
                        label: Text(option.label),
                        selected: option == scope,
                        showCheckmark: false,
                        side: BorderSide.none,
                        shape: const StadiumBorder(),
                        backgroundColor: ink,
                        selectedColor: raised,
                        onSelected: (_) => setState(() => scope = option),
                      ),
                    ),
                ],
              ),
            ),
          ),
          Expanded(child: widget.results(input.text, scope)),
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
            child: Row(
              children: [
                Expanded(
                  child: GlassSurface(
                    child: TextField(
                      controller: input,
                      autofocus: true,
                      textInputAction: TextInputAction.search,
                      onChanged: (_) => setState(() {}),
                      decoration: InputDecoration(
                        hintText: 'Cerca in AuraChat',
                        filled: false,
                        prefixIcon: const Icon(Icons.search_rounded),
                        suffixIcon: input.text.isEmpty
                            ? null
                            : IconButton(
                                tooltip: 'Cancella ricerca',
                                icon: const Icon(Icons.cancel_rounded),
                                onPressed: () => setState(input.clear),
                              ),
                        border: InputBorder.none,
                        contentPadding: const EdgeInsets.symmetric(
                          vertical: 14,
                        ),
                      ),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                RoundButton(
                  icon: Icons.close_rounded,
                  label: 'Chiudi ricerca',
                  onPressed: () => Navigator.pop(context),
                ),
              ],
            ),
          ),
        ],
      ),
    ),
  );
}

/// Session-local navigation state, independent for the home and the drawer.
class LibraryFolds {
  LibraryFolds({bool recentsOpen = true})
    : closed = {if (!recentsOpen) LibraryScope.chats};
  final Set<LibraryScope> closed;
  final projects = <String>{};
}

class ChatLibrary extends StatefulWidget {
  const ChatLibrary({
    super.key,
    required this.projects,
    required this.chats,
    required this.onSelect,
    required this.onNew,
    this.agents = const {},
    this.selectedId,
    this.query = '',
    this.scope = LibraryScope.all,
    this.working = const {},
    this.folds,
    this.drawerHeader,
  });
  final Map<String, dynamic> projects;
  final List<Map<String, dynamic>> chats;

  /// Live Super agents by id (`ChatIndex.agents`).
  final Map<String, Map<String, dynamic>> agents;
  final ValueChanged<Map<String, dynamic>> onSelect;
  final ValueChanged<String?>? onNew;
  final LibraryFolds? folds;
  final Widget? drawerHeader;
  final String? selectedId;
  final String query;
  final LibraryScope scope;
  final Set<String> working;
  @override
  State<ChatLibrary> createState() => _ChatLibraryState();
}

class _ChatLibraryState extends State<ChatLibrary> {
  final searchProjects = <String>{};

  bool open(LibraryScope section) =>
      widget.folds?.closed.contains(section) != true;

  Widget heading(LibraryScope section, String label) {
    final title = Text(
      label,
      style: const TextStyle(
        color: muted,
        fontSize: 14,
        height: 1.3,
        fontWeight: FontWeight.w600,
      ),
    );
    final folds = widget.folds;
    if (folds == null) {
      return Padding(
        padding: const EdgeInsets.fromLTRB(4, 12, 4, 8),
        child: title,
      );
    }
    return Semantics(
      button: true,
      expanded: open(section),
      child: ListTile(
        minTileHeight: 48,
        contentPadding: const EdgeInsets.symmetric(horizontal: 4),
        title: title,
        trailing: Icon(
          open(section) ? Icons.expand_more : Icons.chevron_right,
          size: 20,
        ),
        onTap: () => setState(() {
          if (!folds.closed.remove(section)) folds.closed.add(section);
        }),
      ),
    );
  }

  /// Agents by `position`, each with its direct chat (null until the PC
  /// publishes it) and its other chats; then the team chat, if any.
  List<Widget> agentSection(String query) {
    if (!open(LibraryScope.agents)) {
      return [
        if (widget.drawerHeader != null ||
            widget.agents.isNotEmpty ||
            widget.chats.any((c) => c['type'] == 'team_management'))
          heading(LibraryScope.agents, 'Super agents'),
      ];
    }
    bool matches(Map<String, dynamic> chat) =>
        (chat['title'] ?? '').toString().toLowerCase().contains(query);
    final agents = widget.agents.values.toList()
      ..sort((a, b) {
        final order = ((a['position'] as num?) ?? 0).compareTo(
          (b['position'] as num?) ?? 0,
        );
        return order != 0
            ? order
            : (a['name'] ?? '').toString().compareTo(
                (b['name'] ?? '').toString(),
              );
      });
    final rows = <Widget>[];
    for (final agent in agents) {
      final id = agent['id'] as String;
      final name = (agent['name'] as String?)?.trim();
      final direct = widget.chats
          .where((c) => c['id'] == '$id-direct')
          .firstOrNull;
      final others = widget.chats
          .where(
            (c) =>
                agentChat(c) &&
                c['type'] != 'team_management' &&
                c['agent_id'] == id &&
                c['id'] != '$id-direct',
          )
          .toList();
      final nameMatches = (name ?? '').toLowerCase().contains(query);
      final shownOthers = query.isEmpty || nameMatches
          ? others
          : others.where(matches).toList();
      if (query.isNotEmpty &&
          !nameMatches &&
          shownOthers.isEmpty &&
          (direct == null || !matches(direct))) {
        continue;
      }
      final role = (agent['role'] as String?)?.trim() ?? '';
      rows
        ..add(
          ListTile(
            key: ValueKey('agent-$id'),
            contentPadding: const EdgeInsets.symmetric(horizontal: 4),
            minLeadingWidth: 28,
            horizontalTitleGap: 12,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(14),
            ),
            selected: direct != null && widget.selectedId == direct['id'],
            selectedTileColor: panel,
            selectedColor: textColor,
            enabled: direct != null,
            leading: AgentAvatar(
              AgentLook.of(agent, fallbackName: 'Agente'),
              paused: agent['state'] == 'paused',
            ),
            title: Text(
              name == null || name.isEmpty ? 'Agente' : name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(fontSize: 16, height: 1.3),
            ),
            subtitle: direct == null || role.isNotEmpty
                ? Text(
                    direct == null ? 'Chat non ancora disponibile' : role,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(color: muted, fontSize: 13),
                  )
                : null,
            trailing: direct != null && widget.working.contains(direct['id'])
                ? const SizedBox(
                    width: 16,
                    height: 16,
                    child: CircularProgressIndicator(strokeWidth: 1.6),
                  )
                : null,
            onTap: direct == null ? null : () => widget.onSelect(direct),
          ),
        )
        ..addAll(shownOthers.map((c) => chatRow(c, indent: 40)));
    }
    final team = widget.chats
        .where(
          (c) =>
              c['type'] == 'team_management' &&
              (query.isEmpty || matches(c) || 'team'.contains(query)),
        )
        .firstOrNull;
    if (team != null) {
      rows.add(
        ListTile(
          key: const ValueKey('agent-team'),
          contentPadding: const EdgeInsets.symmetric(horizontal: 4),
          minLeadingWidth: 28,
          horizontalTitleGap: 12,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(14),
          ),
          selected: widget.selectedId == team['id'],
          selectedTileColor: panel,
          selectedColor: textColor,
          leading: const SizedBox(
            width: 28,
            child: Icon(Icons.groups_2_outlined, size: 22, color: muted),
          ),
          title: Text(
            (team['title'] as String?)?.trim().isNotEmpty == true
                ? team['title'] as String
                : 'Team',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: 16, height: 1.3),
          ),
          trailing: widget.working.contains(team['id'])
              ? const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(strokeWidth: 1.6),
                )
              : null,
          onTap: () => widget.onSelect(team),
        ),
      );
    }
    if (rows.isEmpty && widget.drawerHeader == null) return const [];
    return [
      heading(LibraryScope.agents, 'Super agents'),
      if (rows.isEmpty)
        const ListTile(title: Text('Nessun Super agent.'))
      else
        ...rows,
      const SizedBox(height: 16),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final query = widget.query.trim().toLowerCase();
    final drawer = widget.drawerHeader != null;
    final expanded = widget.folds?.projects ?? searchProjects;
    // Agent and team chats live in the agents section only (contracts §4.6).
    final chats = widget.chats.where((c) => !agentChat(c)).toList();
    final matches = chats
        .where(
          (c) => (c['title'] ?? '').toString().toLowerCase().contains(query),
        )
        .toList();
    final projects = widget.projects.entries
        .where(
          (p) =>
              query.isEmpty ||
              (p.value['name'] ?? '').toString().toLowerCase().contains(
                query,
              ) ||
              matches.any((c) => c['project_id'] == p.key),
        )
        .toList();
    final recent = drawer
        ? matches.take(12)
        : widget.scope == LibraryScope.chats
        ? matches
        : matches.where((c) => c['project_id'] == null).toList();
    final agentRows =
        widget.scope == LibraryScope.all || widget.scope == LibraryScope.agents
        ? agentSection(query)
        : const <Widget>[];
    return ListView(
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
      children: [
        ?widget.drawerHeader,
        ...agentRows,
        if (widget.scope == LibraryScope.agents && agentRows.isEmpty)
          const ListTile(title: Text('Nessun agente trovato.')),
        if (widget.scope == LibraryScope.projects && projects.isEmpty)
          const ListTile(title: Text('Nessun progetto trovato.')),
        if ((widget.scope == LibraryScope.all ||
                widget.scope == LibraryScope.projects) &&
            (projects.isNotEmpty || drawer)) ...[
          heading(LibraryScope.projects, 'Progetti'),
          if (open(LibraryScope.projects) && projects.isEmpty)
            const ListTile(title: Text('Nessun progetto sul PC.')),
          if (open(LibraryScope.projects))
            ...projects.map((p) {
              final open = expanded.contains(p.key) || query.isNotEmpty;
              final children = chats
                  .where(
                    (c) =>
                        c['project_id'] == p.key &&
                        (query.isEmpty ||
                            matches.contains(c) ||
                            p.value['name'].toString().toLowerCase().contains(
                              query,
                            )),
                  )
                  .toList();
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: ListTile(
                          contentPadding: const EdgeInsets.symmetric(
                            horizontal: 4,
                          ),
                          minLeadingWidth: 22,
                          horizontalTitleGap: 12,
                          shape: RoundedRectangleBorder(
                            borderRadius: BorderRadius.circular(14),
                          ),
                          leading: AuraGlyph(
                            open ? 'folder_open' : 'folder_closed',
                            size: 22,
                          ),
                          title: Text(
                            p.value['name'] ?? 'Progetto',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(fontSize: 16, height: 1.3),
                          ),
                          onTap: () => setState(
                            () => open
                                ? expanded.remove(p.key)
                                : expanded.add(p.key),
                          ),
                        ),
                      ),
                      if (open)
                        RoundButton(
                          compact: true,
                          label: 'Nuova chat in ${p.value['name']}',
                          onPressed: widget.onNew == null
                              ? null
                              : () => widget.onNew!(p.key),
                          icon: Icons.edit_outlined,
                          glyph: const AuraGlyph('new_chat', size: 22),
                        ),
                    ],
                  ),
                  projectExpansion(
                    context,
                    !open
                        ? const SizedBox(width: double.infinity)
                        : Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: children.isEmpty
                                ? [
                                    const Padding(
                                      padding: EdgeInsets.fromLTRB(
                                        44,
                                        12,
                                        4,
                                        16,
                                      ),
                                      child: Text(
                                        'Nessuna chat in questo progetto.',
                                        style: TextStyle(color: muted),
                                      ),
                                    ),
                                  ]
                                : children
                                      .map((c) => chatRow(c, indent: 40))
                                      .toList(),
                          ),
                  ),
                ],
              );
            }),
          const SizedBox(height: 16),
        ],
        if (widget.scope == LibraryScope.all ||
            widget.scope == LibraryScope.chats) ...[
          Row(
            children: [
              Expanded(
                child: heading(
                  LibraryScope.chats,
                  query.isEmpty && widget.scope != LibraryScope.chats
                      ? 'Recenti'
                      : 'Conversazioni',
                ),
              ),
              if (!drawer)
                RoundButton(
                  compact: true,
                  label: 'Nuova chat',
                  onPressed: widget.onNew == null
                      ? null
                      : () => widget.onNew!(null),
                  icon: Icons.edit_outlined,
                  glyph: const AuraGlyph('new_chat', size: 22),
                ),
            ],
          ),
          if (open(LibraryScope.chats) &&
              recent.isEmpty &&
              (query.isEmpty ||
                  widget.scope == LibraryScope.chats ||
                  projects.isEmpty && agentRows.isEmpty))
            Padding(
              padding: const EdgeInsets.fromLTRB(4, 16, 4, 24),
              child: Text(
                query.isEmpty
                    ? 'Le tue chat appariranno qui.'
                    : 'Nessuna conversazione trovata.',
                style: const TextStyle(color: muted),
              ),
            ),
          if (open(LibraryScope.chats)) ...recent.map(chatRow),
        ],
      ],
    );
  }

  Widget projectExpansion(BuildContext context, Widget child) {
    // A static subtree also avoids zero-duration AnimatedSize layout mutations.
    if (MediaQuery.disableAnimationsOf(context)) return child;
    return AnimatedSize(
      duration: const Duration(milliseconds: 200),
      curve: Curves.easeOutCubic,
      alignment: Alignment.topCenter,
      child: child,
    );
  }

  Widget chatRow(Map<String, dynamic> chat, {double indent = 0}) => Padding(
    padding: EdgeInsets.only(left: indent),
    child: ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 4),
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
      selected: widget.selectedId == chat['id'],
      selectedTileColor: panel,
      selectedColor: textColor,
      title: Text(
        chat['title'] ?? 'Chat',
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: const TextStyle(fontSize: 16, height: 1.35),
      ),
      trailing: widget.working.contains(chat['id'])
          ? const SizedBox(
              width: 16,
              height: 16,
              child: CircularProgressIndicator(strokeWidth: 1.6),
            )
          : null,
      onTap: () => widget.onSelect(chat),
    ),
  );
}

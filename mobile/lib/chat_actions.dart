import 'package:flutter/material.dart';
import 'agent_sessions.dart' show englishSessions;
import 'prompt_edit.dart';
import 'ui.dart';

class EditPromptDialog extends StatefulWidget {
  const EditPromptDialog({super.key, required this.prompt});
  final SavedPromptEdit prompt;

  @override
  State<EditPromptDialog> createState() => _EditPromptDialogState();
}

class _EditPromptDialogState extends State<EditPromptDialog> {
  late final text = TextEditingController(text: widget.prompt.text);

  @override
  void dispose() {
    text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final prompt = widget.prompt;
    return AlertDialog(
      scrollable: true,
      title: const Text('Modifica messaggio'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            prompt.subsequent == 1
                ? 'Quando invii, la risposta successiva viene sostituita da una nuova risposta.'
                : 'Quando invii, i ${prompt.subsequent} messaggi successivi vengono eliminati e la chat riparte da qui.',
          ),
          const SizedBox(height: 16),
          TextField(
            autofocus: true,
            controller: text,
            minLines: 2,
            maxLines: 5,
            decoration: const InputDecoration(labelText: 'Messaggio'),
          ),
          if (prompt.hasAttachments)
            Text('Allegati mantenuti: ${prompt.attachments.length}'),
        ],
      ),
      actions: [
        RDButton.text(
          onPressed: () => Navigator.pop(context),
          child: const Text('Annulla'),
        ),
        ValueListenableBuilder<TextEditingValue>(
          valueListenable: text,
          builder: (_, value, _) => RDButton.filled(
            onPressed: prompt.accepts(value.text)
                ? () => Navigator.pop(context, value.text)
                : null,
            child: const Text('Invia modifica'),
          ),
        ),
      ],
    );
  }
}

enum ChatAction { recap, closeSession, rename, copy, delete }

class ChatActionsMenu extends StatefulWidget {
  const ChatActionsMenu({
    super.key,
    required this.onSelected,
    this.onNew,
    this.canModify = true,
    this.canCopy = true,
    this.canCloseSession = false,
    this.title,
  });

  final ValueChanged<ChatAction> onSelected;
  final VoidCallback? onNew;
  final String? title;
  final bool canModify, canCopy;

  /// Only an idle direct chat with an open current session exposes this action.
  final bool canCloseSession;

  @override
  State<ChatActionsMenu> createState() => _ChatActionsMenuState();
}

class _ChatActionsMenuState extends State<ChatActionsMenu> {
  bool open = false;

  @override
  Widget build(BuildContext context) => Opacity(
    opacity: open ? 0 : 1,
    child: IgnorePointer(
      ignoring: open,
      child: GlassSurface(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (widget.onNew != null)
              RDButton.icon(
                tooltip: 'Nuova chat',
                onPressed: widget.onNew,
                icon: const Icon(Icons.edit_square),
                style: glassButtonStyle(),
              ),
            Builder(
              builder: (anchor) => RDButton.icon(
                tooltip: 'Opzioni chat',
                icon: const Icon(Icons.more_horiz_rounded),
                style: glassButtonStyle().copyWith(
                  fixedSize: const WidgetStatePropertyAll(Size.square(48)),
                  padding: const WidgetStatePropertyAll(EdgeInsets.zero),
                  tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                ),
                onPressed: () async {
                  setState(() => open = true);
                  ChatAction? action;
                  try {
                    action = await showGlassMenu<ChatAction>(
                      context: anchor,
                      title: widget.title,
                      coverAnchor: true,
                      entries: [
                        const GlassMenuEntry(
                          value: ChatAction.recap,
                          icon: Icons.fact_check_outlined,
                          label: 'Attività e cambiamenti',
                          subtitle: 'Git, output, fonti e agenti',
                        ),
                        if (widget.canCloseSession)
                          GlassMenuEntry(
                            value: ChatAction.closeSession,
                            icon: Icons.check_circle_outline_rounded,
                            label: englishSessions(context)
                                ? 'Close session'
                                : 'Chiudi sessione',
                            subtitle: englishSessions(context)
                                ? 'Your next message starts a new session'
                                : 'Il prossimo messaggio inizia una nuova sessione',
                          ),
                        GlassMenuEntry(
                          value: ChatAction.rename,
                          enabled: widget.canModify,
                          icon: Icons.edit_outlined,
                          label: 'Rinomina chat',
                        ),
                        GlassMenuEntry(
                          value: ChatAction.copy,
                          enabled: widget.canCopy,
                          icon: Icons.copy_outlined,
                          label: 'Copia conversazione',
                        ),
                        GlassMenuEntry(
                          value: ChatAction.delete,
                          enabled: widget.canModify,
                          destructive: true,
                          icon: Icons.delete_outline_rounded,
                          label: 'Elimina chat',
                        ),
                      ],
                    );
                  } finally {
                    if (mounted) setState(() => open = false);
                  }
                  if (mounted && action != null) widget.onSelected(action);
                },
              ),
            ),
          ],
        ),
      ),
    ),
  );
}

class RenameChatDialog extends StatefulWidget {
  const RenameChatDialog({super.key, required this.title});
  final String title;
  @override
  State<RenameChatDialog> createState() => _RenameChatDialogState();
}

class _RenameChatDialogState extends State<RenameChatDialog> {
  final form = GlobalKey<FormState>();
  late final TextEditingController title = TextEditingController(
    text: widget.title,
  );
  @override
  void dispose() {
    title.dispose();
    super.dispose();
  }

  void save() {
    if (form.currentState!.validate()) {
      Navigator.pop(context, title.text.trim());
    }
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Rinomina chat'),
    content: Form(
      key: form,
      child: TextFormField(
        controller: title,
        autofocus: true,
        maxLength: 160,
        decoration: const InputDecoration(labelText: 'Titolo della chat'),
        validator: (value) => value == null || value.trim().isEmpty
            ? 'Inserisci un titolo'
            : null,
        onFieldSubmitted: (_) => save(),
      ),
    ),
    actions: [
      RDButton.text(
        onPressed: () => Navigator.pop(context),
        child: const Text('Annulla'),
      ),
      RDButton.filled(onPressed: save, child: const Text('Salva')),
    ],
  );
}

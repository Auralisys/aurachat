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
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Annulla'),
        ),
        ValueListenableBuilder<TextEditingValue>(
          valueListenable: text,
          builder: (_, value, _) => FilledButton(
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

class ChatActionsMenu extends StatelessWidget {
  const ChatActionsMenu({
    super.key,
    required this.onSelected,
    this.onNew,
    this.canModify = true,
    this.canCopy = true,
    this.canCloseSession = false,
  });

  final ValueChanged<ChatAction> onSelected;
  final VoidCallback? onNew;
  final bool canModify, canCopy;

  /// Only an idle direct chat with an open current session exposes this action.
  final bool canCloseSession;

  @override
  Widget build(BuildContext context) => GlassSurface(
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (onNew != null)
          IconButton(
            tooltip: 'Nuova chat',
            onPressed: onNew,
            icon: const Icon(Icons.edit_square),
            style: glassButtonStyle(),
          ),
        PopupMenuButton<ChatAction>(
          tooltip: 'Opzioni chat',
          icon: const Icon(Icons.more_horiz_rounded),
          constraints: const BoxConstraints(minWidth: 200),
          style: glassButtonStyle().copyWith(
            fixedSize: const WidgetStatePropertyAll(Size.square(48)),
            padding: const WidgetStatePropertyAll(EdgeInsets.zero),
            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          ),
          onSelected: onSelected,
          itemBuilder: (context) => [
            const PopupMenuItem(
              value: ChatAction.recap,
              child: ListTile(
                contentPadding: EdgeInsets.zero,
                leading: Icon(Icons.fact_check_outlined),
                title: Text('Attività e cambiamenti'),
                subtitle: Text('Git, output, fonti e agenti'),
              ),
            ),
            if (canCloseSession)
              PopupMenuItem(
                value: ChatAction.closeSession,
                child: ListTile(
                  contentPadding: EdgeInsets.zero,
                  leading: const Icon(Icons.check_circle_outline_rounded),
                  title: Text(
                    englishSessions(context)
                        ? 'Close session'
                        : 'Chiudi sessione',
                  ),
                  subtitle: Text(
                    englishSessions(context)
                        ? 'Your next message starts a new session'
                        : 'Il prossimo messaggio inizia una nuova sessione',
                  ),
                ),
              ),
            const PopupMenuDivider(),
            PopupMenuItem(
              value: ChatAction.rename,
              enabled: canModify,
              child: const ListTile(
                contentPadding: EdgeInsets.zero,
                leading: Icon(Icons.edit_outlined),
                title: Text('Rinomina chat'),
              ),
            ),
            PopupMenuItem(
              value: ChatAction.copy,
              enabled: canCopy,
              child: const ListTile(
                contentPadding: EdgeInsets.zero,
                leading: Icon(Icons.copy_outlined),
                title: Text('Copia conversazione'),
              ),
            ),
            PopupMenuItem(
              value: ChatAction.delete,
              enabled: canModify,
              child: const ListTile(
                contentPadding: EdgeInsets.zero,
                leading: Icon(Icons.delete_outline_rounded),
                title: Text('Elimina chat'),
              ),
            ),
          ],
        ),
      ],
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
      TextButton(
        onPressed: () => Navigator.pop(context),
        child: const Text('Annulla'),
      ),
      FilledButton(onPressed: save, child: const Text('Salva')),
    ],
  );
}

import 'dart:convert';

import 'package:flutter/material.dart';

import 'ui.dart';

const consentKinds = ['reference_access', 'computer'];
const _danger = Color(0xfff08a82);

typedef ConsentDecision = void Function(bool allow, String? scope);

/// An approval request (`V.b_consent` in the prototype). External
/// references and computer use offer a duration; other actions stay
/// «Consenti una volta» / «Rifiuta».
class ConsentCard extends StatelessWidget {
  const ConsentCard({
    super.key,
    required this.approval,
    required this.onDecide,
  });
  final Map<String, dynamic> approval;
  final ConsentDecision onDecide;

  @override
  Widget build(BuildContext context) {
    final action = approval['action'] is Map
        ? approval['action'] as Map
        : const {};
    final kind = action['kind'];
    final scoped = consentKinds.contains(kind);
    final title = switch (kind) {
      'delete_project_chats' => 'Eliminare queste chat del progetto?',
      'reference_access' => 'Consentire la lettura del riferimento esterno?',
      'computer' => 'Consentire al modello di usare il computer?',
      _ => 'È richiesta la tua approvazione',
    };
    final description = switch (kind) {
      'delete_project_chats' =>
        'I messaggi saranno eliminati anche sui dispositivi sincronizzati. '
            'Non è un’archiviazione e non è ripristinabile dall’app. '
            'I file del progetto restano intatti.',
      'computer' =>
        'Il modello potrà vedere le finestre aperte e lo schermo del computer '
            'e usare mouse e tastiera nelle altre app, mai nelle finestre di AuraChat. '
            'Il consenso vale solo in questa chat, per la durata che scegli, e mai oltre '
            'il logout o l’uscita da AuraChat sul computer. Il modello può cercare e aprire app. '
            'Screenshot e testo dei controlli richiesti vengono inviati al modello configurato. '
            'Se usi mouse o tastiera, il modello aspetta 5 secondi di inattività. '
            'Ferma, nella fascia sul computer, annulla il turno.',
      'reference_access' =>
        'Sola lettura del percorso indicato e dei file al suo interno, solo in questa chat, '
            'per la durata che scegli e mai oltre il logout o l’uscita da AuraChat sul computer. '
            'Nascondere la finestra non basta. Non viene aggiunto al progetto e non autorizza '
            'scritture o comandi. I contenuti letti vengono inviati al modello configurato.',
      _ => null,
    };
    const button = TextStyle(fontSize: 15, fontWeight: FontWeight.w600);
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(24),
    );
    ButtonStyle filled(Color background, Color foreground) =>
        FilledButton.styleFrom(
          backgroundColor: background,
          foregroundColor: foreground,
          minimumSize: const Size(0, 48),
          padding: const EdgeInsets.symmetric(horizontal: 20),
          shape: shape,
          textStyle: button,
        );
    Widget choice(
      String key,
      String label,
      String? scope, {
      bool primary = false,
    }) => RDButton.filled(
      key: ValueKey('consent-$key'),
      style: primary ? filled(violet, Colors.white) : filled(input, textColor),
      onPressed: () => onDecide(true, scope),
      child: Text(label),
    );
    final deny = RDButton.text(
      key: const ValueKey('consent-deny'),
      style: TextButton.styleFrom(
        foregroundColor: _danger,
        minimumSize: const Size.fromHeight(48),
        shape: shape,
        textStyle: button,
      ),
      onPressed: () => onDecide(false, null),
      child: const Text('Rifiuta'),
    );
    return Container(
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
      decoration: BoxDecoration(
        color: panel,
        borderRadius: BorderRadius.circular(20),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Container(
                width: 40,
                height: 40,
                decoration: const BoxDecoration(
                  color: input,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  switch (kind) {
                    'computer' => Icons.mouse_outlined,
                    'reference_access' => Icons.folder_open_outlined,
                    _ => Icons.shield_outlined,
                  },
                  size: 22,
                  color: orchid,
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      style: const TextStyle(
                        fontSize: 16,
                        height: 1.3,
                        fontWeight: FontWeight.w600,
                        color: textColor,
                      ),
                    ),
                    if (description != null)
                      Padding(
                        padding: const EdgeInsets.only(top: 2),
                        child: Text(
                          description,
                          style: const TextStyle(
                            fontSize: 14,
                            height: 1.4,
                            color: muted,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ],
          ),
          if (kind == 'delete_project_chats') ...[
            Padding(
              padding: const EdgeInsets.only(top: 12, bottom: 8),
              child: Text(
                '${action['project'] ?? ''}',
                style: const TextStyle(fontWeight: FontWeight.w600),
              ),
            ),
            for (final chat
                in (action['chats'] as List? ?? const []).whereType<Map>())
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Text('${chat['title']} (${chat['id']})'),
              ),
          ],
          if (kind == 'reference_access' && action['path'] != null)
            Container(
              margin: const EdgeInsets.only(top: 12),
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              decoration: BoxDecoration(
                color: ink,
                borderRadius: BorderRadius.circular(12),
              ),
              child: SelectableText(
                '${action['path']}',
                style: const TextStyle(
                  fontSize: 13,
                  height: 1.5,
                  fontFamily: 'monospace',
                  color: muted,
                ),
              ),
            ),
          RDDisclosure(
            tilePadding: EdgeInsets.zero,
            title: const Text('Dettagli operazione'),
            children: [
              SelectableText(
                const JsonEncoder.withIndent('  ').convert(action),
                style: const TextStyle(fontSize: 12),
              ),
            ],
          ),
          if (scoped) ...[
            // The prototype's wrapping row: on a phone each button takes the
            // full width.
            choice(
              'ten-minutes',
              'Consenti per 10 minuti',
              'ten_minutes',
              primary: true,
            ),
            const SizedBox(height: 8),
            choice('chat', 'Consenti per questa chat', 'chat_session'),
            const SizedBox(height: 8),
            choice('once', 'Solo questa volta', 'once'),
            const SizedBox(height: 4),
            deny,
          ] else
            Wrap(
              alignment: WrapAlignment.end,
              spacing: 8,
              children: [
                RDButton.text(
                  key: const ValueKey('consent-deny'),
                  onPressed: () => onDecide(false, null),
                  child: const Text('Rifiuta'),
                ),
                RDButton.filled(
                  key: const ValueKey('consent-once'),
                  onPressed: () => onDecide(true, null),
                  child: Text(
                    kind == 'delete_project_chats'
                        ? 'Elimina queste chat'
                        : 'Consenti una volta',
                  ),
                ),
              ],
            ),
        ],
      ),
    );
  }
}

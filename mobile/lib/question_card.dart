import 'package:flutter/material.dart';

import 'ui.dart';

class _AnswerDraft {
  String action = 'answer';
  final Set<String> selected = {};
}

/// Interactive question card, mirroring `desktop/ui/questions.js`. Supports a
/// single question or a flat batch (up to twelve), single/multiple choice,
/// a free-text custom answer and the Discuss / Skip / close (cancel) actions.
class QuestionCard extends StatefulWidget {
  const QuestionCard({
    super.key,
    required this.question,
    required this.onSubmit,
  });

  final Map<String, dynamic> question;
  final Future<void> Function(Map<String, dynamic> answer) onSubmit;

  @override
  State<QuestionCard> createState() => _QuestionCardState();
}

class _QuestionCardState extends State<QuestionCard> {
  late final bool batch;
  late final List<Map<String, dynamic>> items;
  late final List<_AnswerDraft> drafts;
  late final List<TextEditingController> customControllers;
  int index = 0;
  bool submitting = false;
  String? error;

  @override
  void initState() {
    super.initState();
    final raw = widget.question['questions'];
    if (raw is List && raw.isNotEmpty) {
      batch = true;
      items = raw
          .whereType<Map>()
          .map((e) => Map<String, dynamic>.from(e))
          .toList();
    } else {
      batch = false;
      items = [widget.question];
    }
    drafts = List.generate(items.length, (_) => _AnswerDraft());
    customControllers = List.generate(
      items.length,
      (_) => TextEditingController(),
    );
    // The recommended answer starts selected, as on desktop (plan §9).
    for (var i = 0; i < items.length; i++) {
      final recommended = recommendedOf(items[i]);
      if (recommended.isEmpty) continue;
      if (choicesOf(items[i]).isEmpty) {
        customControllers[i].text = recommended.single;
      } else {
        drafts[i].selected.addAll(recommended);
      }
    }
  }

  static List<String> choicesOf(Map<String, dynamic> question) =>
      (question['choices'] as List? ?? const []).whereType<String>().toList();

  /// `recommended` is one choice, several joined by " | " for multi_select, or
  /// free text when there are no choices (`questions.rs`).
  static List<String> recommendedOf(Map<String, dynamic> question) {
    final value = question['recommended'];
    if (value is! String || value.trim().isEmpty) return const [];
    final choices = choicesOf(question);
    if (choices.isEmpty) return [value];
    final parts = question['multi_select'] == true
        ? value.split(' | ')
        : [value];
    return parts.where(choices.contains).toList();
  }

  static String? textOf(Map<String, dynamic> question, String key) {
    final value = question[key];
    return value is String && value.trim().isNotEmpty ? value.trim() : null;
  }

  @override
  void dispose() {
    for (final controller in customControllers) {
      controller.dispose();
    }
    super.dispose();
  }

  Map<String, dynamic> get current => items[index];
  _AnswerDraft get draft => drafts[index];
  bool get isLast => index == items.length - 1;

  Map<String, dynamic>? get step {
    if (batch) {
      return {'current': index + 1, 'total': items.length};
    }
    final value = widget.question['step'];
    return value is Map ? Map<String, dynamic>.from(value) : null;
  }

  String get stepLabel {
    final value = step;
    final round = widget.question['round'];
    final parts = [
      if (round is num && round > 0) 'Giro ${round.toInt()}',
      value == null
          ? 'Domanda'
          : 'Domanda ${value['current']} di ${value['total']}',
      ?textOf(current, 'title'),
    ];
    return parts.join(' · ');
  }

  Future<void> respond(String action) async {
    if (submitting) return;
    final selected = action == 'answer'
        ? List<String>.from(drafts[index].selected)
        : <String>[];
    final custom = customControllers[index].text;
    if (action == 'answer' && selected.isEmpty && custom.trim().isEmpty) {
      setState(() => error = 'Seleziona una risposta o scrivi un testo.');
      return;
    }
    if (action != 'cancel') {
      drafts[index].action = action;
      drafts[index]
        ..selected.clear()
        ..selected.addAll(selected);
      if (action == 'skip') customControllers[index].clear();
      if (batch && !isLast && action != 'discuss') {
        setState(() {
          index++;
          error = null;
        });
        return;
      }
    }
    final Map<String, dynamic> answer;
    if (batch) {
      final end = action == 'cancel' ? index : index + 1;
      answer = {
        'action': action == 'discuss'
            ? 'discuss'
            : action == 'cancel'
            ? 'cancel'
            : 'answer',
        'answers': [
          for (var i = 0; i < end; i++)
            {
              'action': drafts[i].action,
              'selected': List<String>.from(drafts[i].selected),
              'custom': customControllers[i].text,
            },
        ],
      };
    } else {
      answer = {
        'action': action,
        'selected': selected,
        'custom': action == 'skip' || action == 'cancel' ? '' : custom,
      };
    }
    setState(() {
      submitting = true;
      error = null;
    });
    try {
      await widget.onSubmit(answer);
    } catch (e) {
      if (mounted) {
        setState(() {
          submitting = false;
          error = e.toString();
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final question = current;
    final questionText = (question['question'] ?? '').toString();
    final multi = question['multi_select'] == true;
    final choices = choicesOf(question);
    final recommended = recommendedOf(question).toSet();
    final why = textOf(question, 'why');
    void selectOne(String? value) {
      if (submitting || value == null) return;
      setState(() {
        draft.selected
          ..clear()
          ..add(value);
        error = null;
      });
    }

    Widget choiceTitle(String choice) => recommended.contains(choice)
        ? Wrap(
            spacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(choice),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                decoration: BoxDecoration(
                  color: violet.withValues(alpha: .25),
                  borderRadius: BorderRadius.circular(999),
                ),
                child: const Text(
                  'Consigliata',
                  style: TextStyle(fontSize: 12, color: orchid),
                ),
              ),
            ],
          )
        : Text(choice);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
      child: Material(
        color: panel,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(20),
          side: BorderSide(color: violet.withValues(alpha: .5)),
        ),
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      stepLabel,
                      style: const TextStyle(fontWeight: FontWeight.w600),
                    ),
                  ),
                  RDButton.icon(
                    tooltip: 'Chiudi',
                    onPressed: submitting ? null : () => respond('cancel'),
                    icon: const Icon(Icons.close_rounded),
                  ),
                ],
              ),
              const SizedBox(height: 4),
              Text(
                questionText,
                style: const TextStyle(
                  height: 1.4,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                multi
                    ? 'Puoi selezionare più opzioni.'
                    : 'Seleziona una risposta.',
                style: const TextStyle(color: muted, fontSize: 12),
              ),
              if (choices.isNotEmpty) ...[
                const SizedBox(height: 8),
                if (multi)
                  ...choices.map((choice) {
                    final checked = draft.selected.contains(choice);
                    void select(bool? value) => setState(() {
                      if (value == true) {
                        draft.selected.add(choice);
                      } else {
                        draft.selected.remove(choice);
                      }
                      error = null;
                    });
                    return RDControl(
                      button: false,
                      onTap: submitting ? null : () => select(!checked),
                      child: CheckboxListTile(
                        value: checked,
                        onChanged: submitting ? null : select,
                        title: choiceTitle(choice),
                        dense: true,
                        controlAffinity: ListTileControlAffinity.leading,
                        contentPadding: EdgeInsets.zero,
                      ),
                    );
                  })
                else
                  RadioGroup<String>(
                    groupValue: draft.selected.isEmpty
                        ? null
                        : draft.selected.first,
                    onChanged: selectOne,
                    child: Column(
                      children: [
                        for (final choice in choices)
                          RDControl(
                            button: false,
                            nativeFocus: true,
                            onTap: submitting ? null : () => selectOne(choice),
                            child: RadioListTile<String>(
                              enabled: !submitting,
                              value: choice,
                              title: choiceTitle(choice),
                              dense: true,
                              contentPadding: EdgeInsets.zero,
                            ),
                          ),
                      ],
                    ),
                  ),
              ],
              if (why != null) ...[
                const SizedBox(height: 8),
                Container(
                  key: const ValueKey('question-why'),
                  padding: const EdgeInsets.all(12),
                  decoration: BoxDecoration(
                    color: ink,
                    borderRadius: BorderRadius.circular(12),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Text(
                        'Perché la consiglio',
                        style: TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                          color: orchid,
                        ),
                      ),
                      const SizedBox(height: 4),
                      Text(
                        why,
                        style: const TextStyle(height: 1.4, fontSize: 14),
                      ),
                    ],
                  ),
                ),
              ],
              const SizedBox(height: 8),
              TextField(
                controller: customControllers[index],
                enabled: !submitting,
                maxLines: null,
                minLines: 1,
                maxLength: 16000,
                decoration: const InputDecoration(
                  labelText: 'Risposta personalizzata',
                  hintText: 'Scrivi qui la tua risposta…',
                  counterText: '',
                ),
                onChanged: (_) => setState(() => error = null),
              ),
              if (error != null) ...[
                const SizedBox(height: 8),
                Text(
                  error!,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ],
              const SizedBox(height: 12),
              Wrap(
                alignment: WrapAlignment.end,
                spacing: 8,
                runSpacing: 8,
                children: [
                  RDButton.text(
                    onPressed: submitting ? null : () => respond('discuss'),
                    child: const Text('Parliamone'),
                  ),
                  if (index > 0)
                    RDButton.text(
                      onPressed: submitting
                          ? null
                          : () => setState(() {
                              index--;
                              error = null;
                            }),
                      child: const Text('Indietro'),
                    ),
                  RDButton.text(
                    onPressed: submitting ? null : () => respond('skip'),
                    child: const Text('Salta'),
                  ),
                  RDButton.filled(
                    onPressed: submitting ? null : () => respond('answer'),
                    child: Text(
                      submitting
                          ? 'Invio…'
                          : batch && !isLast
                          ? 'Avanti'
                          : 'Invia',
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

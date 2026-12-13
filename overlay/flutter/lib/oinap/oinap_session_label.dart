import 'package:flutter/material.dart';

/// The text of a session's tab and window title: `<label> · <ID>`, or the ID alone. The label the
/// admin sent never replaces the ID, so a label cannot pass one PC off as another.
String oinapTabLabel(String id, String? label) {
  final text = label?.trim() ?? '';
  return text.isEmpty ? id : '$text · $id';
}

/// A tab's text: `ПК 07 · Neo · <ID>`, or the ID when there is no label.
class OinapSessionLabel extends StatelessWidget {
  const OinapSessionLabel({super.key, required this.id, this.label});

  final String id;
  final String? label;

  @override
  Widget build(BuildContext context) => Text(
        oinapTabLabel(id, label),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: Theme.of(context).textTheme.labelLarge,
      );
}

import 'package:flutter/material.dart';
import 'package:flutter_hbb/oinap/oinap_keys.dart';

/// The admin client's main window: a hint instead of the "partner ID" field. Typing an ID by hand
/// is still possible, behind "Ещё".
class OinapOpenFromAdmin extends StatefulWidget {
  const OinapOpenFromAdmin(
      {super.key, required this.manual, required this.textOf});

  /// The upstream ID field.
  final Widget manual;

  /// The text of an Oinap key (`oinapText`; tests pass the ru table). Passed in so the widget does not
  /// need `common.dart`, which cannot be loaded without the generated bridge.
  final String Function(String key) textOf;

  @override
  State<OinapOpenFromAdmin> createState() => _OinapOpenFromAdminState();
}

class _OinapOpenFromAdminState extends State<OinapOpenFromAdmin> {
  bool _more = false;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return Container(
      width: 360,
      padding: const EdgeInsets.fromLTRB(20, 24, 20, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.textOf(OinapKeys.openFromAdmin),
              style: text.bodyLarge),
          const SizedBox(height: 8),
          TextButton(
            onPressed: () => setState(() => _more = !_more),
            child: Text(widget.textOf(OinapKeys.more)),
          ),
          if (_more) widget.manual,
        ],
      ),
    );
  }
}

import 'package:flutter/material.dart';
import 'package:flutter_hbb/oinap/oinap_keys.dart';
import 'package:flutter_hbb/oinap/oinap_theme.g.dart';

/// "Только просмотр" in the connection panel when the station gave this connection no keyboard
/// (the view password). Nothing when [viewOnly] is false.
class OinapViewOnlyChip extends StatelessWidget {
  const OinapViewOnlyChip(
      {super.key, required this.viewOnly, required this.textOf});

  final bool viewOnly;

  /// The text of an Oinap key (`oinapText`; tests pass the ru table). Passed in so the widget does not
  /// need `common.dart`, which cannot be loaded without the generated bridge.
  final String Function(String key) textOf;

  @override
  Widget build(BuildContext context) {
    if (!viewOnly) return const SizedBox.shrink();
    return DecoratedBox(
      decoration: BoxDecoration(
        color: OinapColors.raised,
        borderRadius: BorderRadius.circular(OinapRadius.pill),
        border: Border.all(color: OinapColors.lineStrong),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
        child: Text(
          textOf(OinapKeys.viewOnly),
          style: Theme.of(context).textTheme.labelMedium,
        ),
      ),
    );
  }
}

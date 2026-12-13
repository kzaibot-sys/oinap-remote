import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'oinap_strings.dart';
import 'oinap_theme.g.dart';

/// The About window body: the version, the upstream attribution and where the source is.
///
/// Licensing: the attribution (`oinap.about.basedOn`), the upstream copyright line and the AGPL-3.0
/// links must stay; removing them breaks the licence.
class OinapAbout extends StatelessWidget {
  const OinapAbout({
    super.key,
    required this.version,
    this.details = const <String>[],
    this.license = '',
  });

  final String version;

  /// Lines under the version: build date, fingerprint, ID.
  final List<String> details;

  /// The licence text of the build, as `mainGetLicense` returns it; empty for a stock build.
  final String license;

  static const String upstreamCopyright =
      'Copyright © Purslane Tech Pte. Ltd. (RustDesk), AGPL-3.0';

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final link = text.bodyMedium!.copyWith(
      color: OinapColors.text,
      decoration: TextDecoration.underline,
      decorationColor: OinapColors.text3,
    );
    Widget row(Widget child) =>
        Padding(padding: const EdgeInsets.symmetric(vertical: 4), child: child);
    Widget linkRow(String label, String url) => row(
          InkWell(
            onTap: () => launchUrlString(url),
            child: Text(label, style: link),
          ),
        );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            SvgPicture.asset('assets/oinap/logo.svg', width: 32, height: 32),
            const SizedBox(width: 12),
            Text('Oinap Remote', style: text.titleLarge),
          ],
        ),
        const SizedBox(height: 12),
        SelectionArea(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              row(Text(version, style: text.bodyMedium)),
              for (final line in details)
                row(Text(line, style: text.bodyMedium)),
            ],
          ),
        ),
        row(Text(oinapText(OinapKeys.aboutBasedOn), style: text.bodyMedium)),
        linkRow(oinapText(OinapKeys.aboutSource), OinapLinks.source(version)),
        linkRow('LICENSE', OinapLinks.license(version)),
        const SizedBox(height: 12),
        SelectionArea(
          child: Text(
            license.isEmpty
                ? upstreamCopyright
                : '$upstreamCopyright\n$license',
            style: text.bodySmall,
          ),
        ),
      ],
    );
  }
}

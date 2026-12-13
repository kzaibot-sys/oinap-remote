/// Links and the Oinap version. No import of the app (`common.dart`), so `flutter test` can load it.
///
/// The version is the full Oinap version, `1.5.5-oinap.N`: Task 9's build passes it as
/// `--dart-define=OINAP_VERSION=1.5.5-oinap.N`. The release pipeline must push the branch
/// `applied/<version>` (the complete corresponding source, see NOTICE.md) before it publishes.
const String oinapVersion = String.fromEnvironment(
  'OINAP_VERSION',
  defaultValue: '1.5.5-oinap.0',
);

class OinapLinks {
  OinapLinks._();

  static const home = 'https://github.com/kzaibot-sys/oinap-remote';

  /// The complete corresponding source of a release: the applied tree (upstream + overlay + patches).
  static String source(String version) => '$home/tree/applied/$version';

  static String license(String version) =>
      '$home/blob/applied/$version/LICENSE';
}

/// `{0}`, `{1}`, ... in [text] replaced by [args]; a placeholder without an argument stays.
String oinapFormat(String text, List<String> args) {
  var result = text;
  for (var i = 0; i < args.length; i++) {
    result = result.replaceAll('{$i}', args[i]);
  }
  return result;
}

import 'package:flutter_hbb/common.dart' show translate;

/// Keys of the Oinap strings (`overlay/libs/oinap/lang/{ru,kk,en}.json`). The text comes from
/// `translate`: the Rust side looks up `oinap.*` keys in our files before upstream's tables.
class OinapKeys {
  OinapKeys._();

  static const errViewOnly = 'oinap.err.viewOnly';
  static const errDisabled = 'oinap.err.disabled';
  static const errAuditUnavailable = 'oinap.err.auditUnavailable';
  static const viewOnly = 'oinap.viewOnly';
  static const openFromAdmin = 'oinap.openFromAdmin';
  static const aboutSource = 'oinap.about.source';
  static const aboutBasedOn = 'oinap.about.basedOn';
  static const updateInstalled = 'oinap.update.installed';
}

/// Where the project lives. The source link of a release is the tag of the same version.
class OinapLinks {
  OinapLinks._();

  static const home = 'https://github.com/kzaibot-sys/oinap-remote';

  static String source(String version) => '$home/tree/v$version';

  static String license(String version) => '$home/blob/v$version/LICENSE';
}

/// The text of an Oinap key with `{0}`, `{1}`, ... replaced by [args].
String oinapText(String key, [List<String> args = const <String>[]]) =>
    oinapFormat(translate(key), args);

/// `{0}`, `{1}`, ... in [text] replaced by [args]; a placeholder without an argument stays.
String oinapFormat(String text, List<String> args) {
  var result = text;
  for (var i = 0; i < args.length; i++) {
    result = result.replaceAll('{$i}', args[i]);
  }
  return result;
}

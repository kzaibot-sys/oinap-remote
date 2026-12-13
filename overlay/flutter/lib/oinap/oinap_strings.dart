import 'package:flutter_hbb/common.dart' show translate;
import 'package:flutter_hbb/oinap/oinap_links.dart';

// The pages that import this file use `OinapKeys`, `OinapLinks` and `oinapVersion` as well.
export 'package:flutter_hbb/oinap/oinap_keys.dart';
export 'package:flutter_hbb/oinap/oinap_links.dart';

/// The text of an Oinap key with `{0}`, `{1}`, ... replaced by [args].
String oinapText(String key, [List<String> args = const <String>[]]) =>
    oinapFormat(translate(key), args);

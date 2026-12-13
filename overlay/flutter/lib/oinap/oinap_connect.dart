import 'dart:io' show Platform;

import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_hbb/oinap/oinap_uri.dart';

/// Environment variable `--oinap-connect` fills for the client it starts (`oinap::connect::BOOT_URI_ENV`).
const String oinapBootUriEnv = 'OINAP_CONNECT_URI';

/// The boot arguments with the link `--oinap-connect` left in the environment, when this process
/// was started by it. The password is in no command line.
List<String> oinapBootArgs(List<String> args) {
  if (args.length == 1 && args.first == '--oinap-connect') {
    final uri = Platform.environment[oinapBootUriEnv];
    if (uri != null && uri.startsWith('$oinapScheme://')) return [uri];
  }
  return args;
}

/// Prepares the session of the link before it is created, synchronously and in the memory of the
/// Rust side only (no local option): the password is used once, and the label, staff name and
/// release id are kept only if the link carried this user's secret (`oinap::connect::prepare`).
/// `false`: nothing was prepared, the connection must not be made.
bool oinapPrepareConnect(OinapConnect c) {
  try {
    return bind.mainOinapPrepareConnect(
      id: c.id,
      myName: oinapMyName(c) ?? '',
      label: c.label ?? '',
      token: c.token ?? '',
    );
  } catch (_) {
    return false;
  }
}

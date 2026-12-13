/// The link the Oinap admin uses to open a club PC:
/// `oinap-remote://connect?id=<id>&pw=<password>[&kind=desktop|files|terminal][&label=..][&rid=<uuid>][&staff=..]`.
///
/// Pure Dart (no Flutter), so the parser is tested without a device. The same link is built by
/// `overlay/libs/oinap/src/connect.rs` (`to_uri`), checked against the shared vector `uri.specialChars`.
library;

/// What the link opens.
enum OinapKind { desktop, files, terminal }

/// A checked `oinap-remote://connect` link.
class OinapConnect {
  OinapConnect({
    required this.id,
    required this.password,
    this.kind = OinapKind.desktop,
    this.label,
    this.rid,
    this.staff,
    this.token,
  });

  final String id;

  /// Used once: never saved to the partner's config.
  final String password;
  final OinapKind kind;

  /// The tab and window title, e.g. `ПК 07 · Neo`.
  final String? label;

  /// The release (staff action in the admin) this connection belongs to, a lowercase UUID.
  final String? rid;
  final String? staff;

  /// The user's link secret (`tok`), proving the link came from this client's own
  /// `--oinap-connect`. Without it the label, staff name and release id are not trusted.
  final String? token;

  /// Never prints the password or the link secret.
  @override
  String toString() =>
      'OinapConnect(id: $id, kind: $kind, label: $label, rid: $rid, staff: $staff)';
}

const String oinapScheme = 'oinap-remote';
const String oinapConnectAuthority = 'connect';
const int oinapLabelMaxChars = 64;
const int oinapStaffMaxChars = 48;
const int oinapPasswordMaxChars = 256;

final RegExp _idPattern = RegExp(r'^[a-z][a-z0-9_-]{5,15}$');
final RegExp _ridPattern = RegExp(
    r'^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$');
final RegExp _control = RegExp(r'[\u0000-\u001f\u007f-\u009f]');

/// Text for the UI: control characters dropped, cut to [max] characters (not UTF-16 units),
/// `null` when nothing is left.
String? _displayText(String? text, int max) {
  if (text == null) return null;
  final cleaned = String.fromCharCodes(
          text.replaceAll(_control, '').runes.take(max))
      .trim();
  return cleaned.isEmpty ? null : cleaned;
}

OinapKind _kindOf(String? text) {
  switch (text?.toLowerCase()) {
    case 'files':
      return OinapKind.files;
    case 'terminal':
      return OinapKind.terminal;
    default:
      return OinapKind.desktop;
  }
}

/// The connection a link asks for, or `null` when it is not ours (it then goes the upstream way)
/// or lacks what a connection needs. Only `oinap-remote://connect` is accepted; parameter names
/// are case-insensitive, unknown parameters are ignored.
OinapConnect? parseOinapUri(Uri uri) {
  if (uri.scheme != oinapScheme || uri.authority != oinapConnectAuthority) {
    return null;
  }
  final Map<String, String> q;
  try {
    q = uri.queryParameters.map((k, v) => MapEntry(k.toLowerCase(), v));
  } catch (_) {
    return null;
  }
  final id = q['id'];
  final pw = q['pw'];
  if (id == null || !_idPattern.hasMatch(id)) return null;
  if (pw == null ||
      pw.isEmpty ||
      pw.runes.length > oinapPasswordMaxChars ||
      _control.hasMatch(pw)) {
    return null;
  }
  final rid = q['rid']?.toLowerCase();
  return OinapConnect(
    id: id,
    password: pw,
    kind: _kindOf(q['kind']),
    label: _displayText(q['label'], oinapLabelMaxChars),
    rid: rid != null && _ridPattern.hasMatch(rid) ? rid : null,
    staff: _displayText(q['staff'], oinapStaffMaxChars),
    token: q['tok'],
  );
}

/// The arguments `handleUriLink` understands: `--connect`, `--file-transfer`, `--terminal-admin`.
List<String> oinapToCmdArgs(OinapConnect c) {
  final command = switch (c.kind) {
    OinapKind.desktop => '--connect',
    OinapKind.files => '--file-transfer',
    OinapKind.terminal => '--terminal-admin',
  };
  return [command, c.id, '--password', c.password];
}

/// `LoginRequest.my_name`: `<staff> · oinap:<rid>`; the station reads the release id from its end
/// (`oinap::rid::parse_rid`). `null` without a release id: the machine's own name is then used.
String? oinapMyName(OinapConnect c) {
  final rid = c.rid;
  if (rid == null) return null;
  final staff = c.staff;
  return staff == null ? 'oinap:$rid' : '$staff · oinap:$rid';
}

/// A link or argument as it may be printed: for the `oinap-remote://` scheme the query (password,
/// link secret, names) becomes `<redacted>`. Every place that prints a link or the launch
/// arguments goes through this (or [oinapRedactArgs]).
String oinapRedact(String text) {
  const prefix = '$oinapScheme://';
  if (text.length < prefix.length ||
      text.substring(0, prefix.length).toLowerCase() != prefix) {
    return text;
  }
  final q = text.indexOf('?');
  return q < 0 ? text : '${text.substring(0, q)}?<redacted>';
}

/// [oinapRedact] for a list of arguments; also hides the value after `--password`.
List<String> oinapRedactArgs(List<String> args) {
  final out = <String>[];
  for (var i = 0; i < args.length; i++) {
    out.add(i > 0 && args[i - 1] == '--password' ? '<redacted>' : oinapRedact(args[i]));
  }
  return out;
}

/// Keys of the Oinap strings (`overlay/libs/oinap/lang/{ru,kk,en}.json`). The text comes from
/// `translate`: the Rust side looks up `oinap.*` keys in our files before upstream's tables.
class OinapKeys {
  OinapKeys._();

  static const errViewOnly = 'oinap.err.viewOnly';
  static const errDisabled = 'oinap.err.disabled';
  static const errAuditUnavailable = 'oinap.err.auditUnavailable';
  static const viewOnly = 'oinap.viewOnly';
  static const openFromAdmin = 'oinap.openFromAdmin';
  static const more = 'oinap.more';
  static const aboutSource = 'oinap.about.source';
  static const aboutBasedOn = 'oinap.about.basedOn';
  static const updateInstalled = 'oinap.update.installed';
  static const aboutLicense = 'oinap.about.license';
  static const aboutFontLicense = 'oinap.about.fontLicense';
}

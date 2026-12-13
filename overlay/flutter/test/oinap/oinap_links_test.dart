import 'package:flutter_hbb/oinap/oinap_links.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const base = 'https://github.com/kzaibot-sys/oinap-remote';

  test('the source link is the applied tree of the full Oinap version', () {
    expect(
        OinapLinks.source('1.5.5-oinap.1'), '$base/tree/applied/1.5.5-oinap.1');
  });

  test('the licence link is the LICENSE of the same applied tree', () {
    expect(OinapLinks.license('1.5.5-oinap.1'),
        '$base/blob/applied/1.5.5-oinap.1/LICENSE');
  });

  test('the default Oinap version is a full 1.5.5-oinap.N string', () {
    expect(oinapVersion, matches(RegExp(r'^\d+\.\d+\.\d+-oinap\.\d+$')));
  });

  test('home is the repository', () {
    expect(OinapLinks.home, base);
  });

  test('placeholders are replaced by position, a missing argument stays', () {
    expect(oinapFormat('Updated to {0}', ['1.5.5-oinap.2']),
        'Updated to 1.5.5-oinap.2');
    expect(oinapFormat('{1} after {0}', ['a', 'b']), 'b after a');
    expect(oinapFormat('{0} and {1}', ['a']), 'a and {1}');
  });
}

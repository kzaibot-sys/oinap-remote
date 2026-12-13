import 'dart:convert';
import 'dart:io';

import 'package:flutter_hbb/oinap/oinap_uri.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const rid = '5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44';

  OinapConnect? parse(String uri) => parseOinapUri(Uri.parse(uri));

  test('a password with every reserved character comes back as it was', () {
    final c = parse(
        'oinap-remote://connect?id=oq37kpgczt&pw=a%26b%23c%2Bd%25e%2Ff%3Dg%20h');
    expect(c, isNotNull);
    expect(c!.id, 'oq37kpgczt');
    expect(c.password, 'a&b#c+d%e/f=g h');
  });

  test('the shared vector uri.specialChars gives the same password', () {
    final v = jsonDecode(
        File('../libs/oinap/tests/vectors/remote-v1.json').readAsStringSync());
    final special = v['uri']['specialChars'];
    final c = parse(special['uri'] as String);
    expect(c!.id, special['id']);
    expect(c.password, special['pw']);
  });

  test('without a password there is no connection', () {
    expect(parse('oinap-remote://connect?id=oq37kpgczt'), isNull);
    expect(parse('oinap-remote://connect?id=oq37kpgczt&pw='), isNull);
  });

  test('without an id there is no connection', () {
    expect(parse('oinap-remote://connect?pw=x'), isNull);
  });

  test('an id that is not one of ours is refused', () {
    expect(parse('oinap-remote://connect?id=--password&pw=x'), isNull);
    expect(parse('oinap-remote://connect?id=Oq37kpgczt&pw=x'), isNull);
    expect(parse('oinap-remote://connect?id=1abcdefg&pw=x'), isNull);
  });

  test('only the connect link of our scheme is ours', () {
    expect(parse('rustdesk://connection/new/123'), isNull);
    expect(parse('rustdesk://connect?id=oq37kpgczt&pw=x'), isNull);
    expect(parse('oinap-remote://config?id=oq37kpgczt&pw=x'), isNull);
    expect(parse('oinap-remote://oq37kpgczt?pw=x'), isNull);
  });

  test('parameter names are case-insensitive', () {
    final c = parse(
        'oinap-remote://connect?ID=oq37kpgczt&PW=x&Kind=Files&LABEL=a&Rid=$rid');
    expect(c!.kind, OinapKind.files);
    expect(c.label, 'a');
    expect(c.rid, rid);
  });

  group('kind', () {
    test('desktop by default', () {
      expect(
          parse('oinap-remote://connect?id=oq37kpgczt&pw=x')!.kind,
          OinapKind.desktop);
    });
    test('an unknown kind is desktop', () {
      expect(
          parse('oinap-remote://connect?id=oq37kpgczt&pw=x&kind=rdp')!.kind,
          OinapKind.desktop);
    });
    test('terminal starts with --terminal-admin', () {
      final c =
          parse('oinap-remote://connect?id=oq37kpgczt&pw=x&kind=terminal')!;
      expect(oinapToCmdArgs(c).first, '--terminal-admin');
    });
  });

  group('command line', () {
    OinapConnect link(String kind) =>
        parse('oinap-remote://connect?id=oq37kpgczt&pw=a%20b&kind=$kind')!;

    test('desktop', () {
      expect(oinapToCmdArgs(link('desktop')),
          ['--connect', 'oq37kpgczt', '--password', 'a b']);
    });
    test('files', () {
      expect(oinapToCmdArgs(link('files')),
          ['--file-transfer', 'oq37kpgczt', '--password', 'a b']);
    });
    test('terminal', () {
      expect(oinapToCmdArgs(link('terminal')),
          ['--terminal-admin', 'oq37kpgczt', '--password', 'a b']);
    });
  });

  group('link secret', () {
    test('is kept for the Rust side to compare', () {
      final c = parse('oinap-remote://connect?id=oq37kpgczt&pw=x&tok=abc');
      expect(c!.token, 'abc');
    });
    test('is absent in a link without it, and never printed', () {
      final c = parse('oinap-remote://connect?id=oq37kpgczt&pw=x');
      expect(c!.token, isNull);
      final d = parse('oinap-remote://connect?id=oq37kpgczt&pw=secretpw&tok=tokentok');
      expect(d.toString(), isNot(contains('secretpw')));
      expect(d.toString(), isNot(contains('tokentok')));
    });
  });

  group('rid, label and staff', () {
    test('a rid that is not a UUID is dropped', () {
      expect(
          parse('oinap-remote://connect?id=oq37kpgczt&pw=x&rid=not-a-uuid')!
              .rid,
          isNull);
    });
    test('a UUID is kept, in lower case', () {
      final c = parse(
          'oinap-remote://connect?id=oq37kpgczt&pw=x&rid=${rid.toUpperCase()}');
      expect(c!.rid, rid);
    });
    test('a label of 100 characters is cut to 64', () {
      final c = parse(
          'oinap-remote://connect?id=oq37kpgczt&pw=x&label=${'я' * 100}');
      expect(c!.label!.runes.length, 64);
    });
    test('a staff name of 100 characters is cut to 48', () {
      final c = parse(
          'oinap-remote://connect?id=oq37kpgczt&pw=x&staff=${'a' * 100}');
      expect(c!.staff!.length, 48);
    });
    test('control characters are dropped from the texts', () {
      final c = parse(
          'oinap-remote://connect?id=oq37kpgczt&pw=x&label=a%0Ab&staff=%0A');
      expect(c!.label, 'ab');
      expect(c.staff, isNull);
    });
  });

  group('what the station reads from the name', () {
    test('staff and release id', () {
      final c = parse(
          'oinap-remote://connect?id=oq37kpgczt&pw=x&staff=%D0%90%D0%B9%D0%B1%D0%B5%D0%BA&rid=$rid')!;
      expect(oinapMyName(c), 'Айбек · oinap:$rid');
    });
    test('no staff', () {
      final c = parse('oinap-remote://connect?id=oq37kpgczt&pw=x&rid=$rid')!;
      expect(oinapMyName(c), 'oinap:$rid');
    });
    test('no release id, no name', () {
      final c = parse('oinap-remote://connect?id=oq37kpgczt&pw=x&staff=A')!;
      expect(oinapMyName(c), isNull);
    });
  });

  group('what may be printed', () {
    test('a link of ours loses its query', () {
      const link =
          'oinap-remote://connect?id=oq37kpgczt&pw=secretpw&tok=tokentok&label=x';
      expect(oinapRedact(link), 'oinap-remote://connect?<redacted>');
      expect(oinapRedact(link).contains('secretpw'), isFalse);
      expect(oinapRedact(link).contains('tokentok'), isFalse);
      expect(oinapRedact(link.toUpperCase()),
          'OINAP-REMOTE://CONNECT?<redacted>');
    });
    test('other text stays', () {
      expect(oinapRedact('rustdesk://connection/new/123'),
          'rustdesk://connection/new/123');
      expect(oinapRedact(''), '');
      expect(oinapRedact('oinap-remote://connect'), 'oinap-remote://connect');
    });
    test('the launch arguments lose the link and the password', () {
      expect(
          oinapRedactArgs([
            'oinap-remote://connect?pw=secretpw',
            '--connect',
            'oq37kpgczt',
            '--password',
            'secretpw'
          ]),
          [
            'oinap-remote://connect?<redacted>',
            '--connect',
            'oq37kpgczt',
            '--password',
            '<redacted>'
          ]);
    });
  });
}

import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/oinap/oinap_open_from_admin.dart';
import 'package:flutter_hbb/oinap/oinap_session_label.dart';
import 'package:flutter_hbb/oinap/oinap_theme.g.dart';
import 'package:flutter_hbb/oinap/oinap_view_only_chip.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, dynamic> _lang(String code) => jsonDecode(
        File('../libs/oinap/lang/$code.json').readAsStringSync())
    as Map<String, dynamic>;

Widget _app(Widget child) => MaterialApp(
      theme: OinapTheme.dark(),
      home: Scaffold(body: Center(child: child)),
    );

void main() {
  final ru = _lang('ru');
  String textOf(String key) => ru[key] as String;

  group('tab label', () {
    test('the label never replaces the id', () {
      expect(oinapTabLabel('oq37kpgczt', 'ПК 07 · Neo'),
          'ПК 07 · Neo · oq37kpgczt');
      expect(oinapTabLabel('oq37kpgczt', '1508372649'),
          '1508372649 · oq37kpgczt');
      expect(oinapTabLabel('oq37kpgczt', null), 'oq37kpgczt');
      expect(oinapTabLabel('oq37kpgczt', ''), 'oq37kpgczt');
      expect(oinapTabLabel('oq37kpgczt', '   '), 'oq37kpgczt');
    });

    testWidgets('a tab shows the PC label next to the id', (tester) async {
      await tester.pumpWidget(
          _app(const OinapSessionLabel(id: 'oq37kpgczt', label: 'ПК 07 · Neo')));
      expect(find.text('ПК 07 · Neo · oq37kpgczt'), findsOneWidget);
    });

    testWidgets('without a label the tab shows the id', (tester) async {
      await tester
          .pumpWidget(_app(const OinapSessionLabel(id: 'oq37kpgczt')));
      expect(find.text('oq37kpgczt'), findsOneWidget);
    });
  });

  group('view only chip', () {
    testWidgets('is shown when the station allows no keyboard',
        (tester) async {
      await tester.pumpWidget(
          _app(OinapViewOnlyChip(viewOnly: true, textOf: textOf)));
      expect(find.text('Только просмотр'), findsOneWidget);
    });

    testWidgets('is absent otherwise', (tester) async {
      await tester.pumpWidget(
          _app(OinapViewOnlyChip(viewOnly: false, textOf: textOf)));
      expect(find.text('Только просмотр'), findsNothing);
    });

    testWidgets('takes its colours from the theme only', (tester) async {
      await tester.pumpWidget(
          _app(OinapViewOnlyChip(viewOnly: true, textOf: textOf)));
      final box = tester.widget<DecoratedBox>(find
          .descendant(
              of: find.byType(OinapViewOnlyChip),
              matching: find.byType(DecoratedBox))
          .first);
      final deco = box.decoration as BoxDecoration;
      expect(deco.color, OinapColors.raised);
      expect(deco.boxShadow, isNull);
    });
  });

  group('main window of the admin client', () {
    testWidgets('shows the hint, the manual id field is behind "More"',
        (tester) async {
      await tester.pumpWidget(_app(OinapOpenFromAdmin(
        textOf: textOf,
        manual: const Text('поле ID'),
      )));
      expect(find.textContaining('Откройте ПК из админки Oinap'),
          findsOneWidget);
      expect(find.text('поле ID'), findsNothing);
      await tester.tap(find.text(textOf('oinap.more')));
      await tester.pumpAndSettle();
      expect(find.text('поле ID'), findsOneWidget);
    });
  });

  test('the new strings exist in ru, kk and en', () {
    for (final code in ['ru', 'kk', 'en']) {
      final t = _lang(code);
      expect(t['oinap.more'], isA<String>(), reason: code);
      expect(t['oinap.viewOnly'], isA<String>(), reason: code);
      expect(t['oinap.openFromAdmin'], isA<String>(), reason: code);
    }
  });
}

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_hbb/oinap/oinap_theme.g.dart';
import 'package:flutter_test/flutter_test.dart';

// WCAG 2.x relative luminance and contrast ratio.
double _channel(int v) {
  final c = v / 255;
  return c <= 0.03928
      ? c / 12.92
      : math.pow((c + 0.055) / 1.055, 2.4).toDouble();
}

double _luminance(Color c) =>
    0.2126 * _channel(c.red) +
    0.7152 * _channel(c.green) +
    0.0722 * _channel(c.blue);

double _contrast(Color a, Color b) {
  final la = _luminance(a), lb = _luminance(b);
  return (math.max(la, lb) + 0.05) / (math.min(la, lb) + 0.05);
}

void main() {
  final theme = OinapTheme.dark();

  test('primary action is the light button from the tokens', () {
    expect(theme.colorScheme.primary, const Color(0xFFEDF2F1));
    expect(theme.colorScheme.onPrimary, const Color(0xFF0A1011));
  });

  test('the theme is dark and has the token surfaces', () {
    expect(theme.brightness, Brightness.dark);
    expect(theme.scaffoldBackgroundColor, OinapColors.bg);
    expect(theme.cardColor, OinapColors.surface);
    expect(theme.dividerColor, OinapColors.line);
    expect(theme.colorScheme.secondary, OinapColors.accent);
    expect(theme.colorScheme.error, OinapColors.alert);
  });

  test('every colour token is present with its value', () {
    expect(OinapColors.bg, const Color(0xFF0A1011));
    expect(OinapColors.surface, const Color(0xFF111A1B));
    expect(OinapColors.raised, const Color(0xFF182324));
    expect(OinapColors.line, const Color(0xFF1F2C2D));
    expect(OinapColors.lineStrong, const Color(0xFF33464A));
    expect(OinapColors.text, const Color(0xFFEDF2F1));
    expect(OinapColors.text2, const Color(0xFF9DAEAC));
    expect(OinapColors.text3, const Color(0xFF71837F));
    expect(OinapColors.primaryBg, const Color(0xFFEDF2F1));
    expect(OinapColors.primaryFg, const Color(0xFF0A1011));
    expect(OinapColors.accent, const Color(0xFF2BB8A8));
    expect(OinapColors.free, const Color(0xFFE3ECEA));
    expect(OinapColors.soon, const Color(0xFFE9A23B));
    expect(OinapColors.alert, const Color(0xFFE5484D));
  });

  test('text on the page background reads at 4.5:1 or better', () {
    expect(
        _contrast(OinapColors.text, OinapColors.bg), greaterThanOrEqualTo(4.5));
    expect(_contrast(OinapColors.text2, OinapColors.bg),
        greaterThanOrEqualTo(4.5));
    expect(_contrast(OinapColors.primaryFg, OinapColors.primaryBg),
        greaterThanOrEqualTo(4.5));
    expect(
        _contrast(theme.colorScheme.onSurface, theme.scaffoldBackgroundColor),
        greaterThanOrEqualTo(4.5));
  });

  test('font is Golos Text with tabular figures', () {
    final body = theme.textTheme.bodyMedium!;
    expect(body.fontFamily, 'Golos Text');
    expect(body.fontFeatures, contains(const FontFeature.tabularFigures()));
    expect(theme.textTheme.titleLarge!.fontFamily, 'Golos Text');
  });

  test('radii and durations follow the tokens', () {
    expect(OinapRadius.s, 6);
    expect(OinapRadius.m, 10);
    expect(OinapRadius.l, 14);
    expect(OinapMotion.instant, const Duration(milliseconds: 80));
    expect(OinapMotion.fast, const Duration(milliseconds: 140));
    expect(OinapMotion.base, const Duration(milliseconds: 200));
    expect(OinapMotion.panel, const Duration(milliseconds: 260));
    expect(OinapMotion.emphasis, const Duration(milliseconds: 420));
  });

  test('no shadows: elevation is zero on cards, dialogs and buttons', () {
    expect(theme.dialogTheme.elevation, 0);
    expect(theme.cardTheme.elevation ?? 0, 0);
    final raised =
        theme.elevatedButtonTheme.style!.elevation!.resolve(<WidgetState>{});
    expect(raised, 0);
  });
}

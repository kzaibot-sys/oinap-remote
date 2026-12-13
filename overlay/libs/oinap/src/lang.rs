//! Oinap strings in ru, kk and en, looked up before upstream's translations.
//!
//! `tr` finds our own keys (`oinap.*`); `translate` is what upstream's `src/lang.rs` calls: our key
//! first, then upstream's table through a closure, with every "RustDesk" in upstream's text
//! turned into "Oinap Remote". The only line that still names upstream is `oinap.about.basedOn`.
use serde_json::Value;
use std::{collections::BTreeMap, sync::OnceLock};

pub const RU: &str = include_str!("../lang/ru.json");
pub const KK: &str = include_str!("../lang/kk.json");
pub const EN: &str = include_str!("../lang/en.json");

/// The name upstream's text is rewritten to.
pub const APP_DISPLAY_NAME: &str = "Oinap Remote";

type Table = BTreeMap<String, String>;

fn parse(json: &str) -> Table {
    let value: Value = serde_json::from_str(json).expect("lang file is valid JSON");
    value
        .as_object()
        .expect("lang file is a JSON object")
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                v.as_str().expect("lang value is a string").to_owned(),
            )
        })
        .collect()
}

fn table(lang: &str) -> &'static Table {
    static TABLES: OnceLock<[Table; 3]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| [parse(RU), parse(KK), parse(EN)]);
    // Upstream calls Kazakh `kz`, locales say `kk`; `en-US` and `kk_KZ` carry a region.
    let code = lang
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    match code.as_str() {
        "kk" | "kz" => &tables[1],
        "en" => &tables[2],
        _ => &tables[0],
    }
}

/// Our string for `key` in `lang` (`ru`, `kk`/`kz`, `en`); any other language gets Russian.
/// `None` when the key is not one of ours.
pub fn tr(key: &str, lang: &str) -> Option<&'static str> {
    table(lang).get(key).map(String::as_str)
}

/// Every (key, text) pair of a language, in key order.
pub fn entries(lang: &str) -> impl Iterator<Item = (&'static str, &'static str)> {
    table(lang).iter().map(|(k, v)| (k.as_str(), v.as_str()))
}

/// Upstream text with the upstream name replaced by ours.
pub fn brand(text: &str) -> String {
    text.replace("RustDesk", APP_DISPLAY_NAME)
}

/// Our key if we have it, else `upstream(key)` with the name replaced.
pub fn translate(key: &str, lang: &str, upstream: impl FnOnce(&str) -> String) -> String {
    match tr(key, lang) {
        Some(ours) => ours.to_owned(),
        None => brand(&upstream(key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tr_finds_each_language() {
        assert_eq!(tr("oinap.viewOnly", "ru"), Some("Только просмотр"));
        assert_eq!(tr("oinap.viewOnly", "kk"), Some("Тек көру"));
        assert_eq!(tr("oinap.viewOnly", "en"), Some("View only"));
    }

    #[test]
    fn tr_takes_upstreams_kazakh_code_and_locale_forms() {
        // Upstream names the Kazakh table `kz`; locales come as `kk_KZ`, `en-US`, `EN`.
        assert_eq!(tr("oinap.viewOnly", "kz"), Some("Тек көру"));
        assert_eq!(tr("oinap.viewOnly", "kk_KZ"), Some("Тек көру"));
        assert_eq!(tr("oinap.viewOnly", "en-US"), Some("View only"));
        assert_eq!(tr("oinap.viewOnly", "EN"), Some("View only"));
    }

    #[test]
    fn unknown_language_is_russian() {
        assert_eq!(tr("oinap.viewOnly", "de"), Some("Только просмотр"));
        assert_eq!(tr("oinap.viewOnly", ""), Some("Только просмотр"));
    }

    #[test]
    fn unknown_key_is_none_in_every_language() {
        for lang in ["ru", "kk", "en", "de"] {
            assert_eq!(tr("About", lang), None);
            assert_eq!(tr("oinap.noSuchKey", lang), None);
        }
    }

    #[test]
    fn brief_strings_are_verbatim() {
        let cases = [
            ("oinap.err.viewOnly", "Пароль только для просмотра. Файлы и терминал недоступны", "Құпиясөз тек көруге арналған. Файлдар мен терминал қолжетімсіз", "View-only password. Files and terminal are not available"),
            ("oinap.err.disabled", "Эта функция на ПК клуба выключена", "Бұл мүмкіндік клуб компьютерінде өшірілген", "This feature is turned off on club PCs"),
            ("oinap.err.auditUnavailable", "ПК не может записать журнал подключений. Подключение запрещено, позовите техника", "Компьютер қосылу журналын жаза алмайды. Қосылуға тыйым салынды, техникті шақырыңыз", "The PC cannot write its connection log. Connection refused, contact a technician"),
            ("oinap.viewOnly", "Только просмотр", "Тек көру", "View only"),
            ("oinap.openFromAdmin", "Откройте ПК из админки Oinap: зал → ПК → «Подключиться»", "Oinap әкімшілігінен ашыңыз: зал → компьютер → «Қосылу»", "Open a PC from Oinap admin: Hall → PC → Connect"),
            ("oinap.about.source", "Исходный код (AGPL-3.0)", "Бастапқы код (AGPL-3.0)", "Source code (AGPL-3.0)"),
            ("oinap.about.basedOn", "Основано на RustDesk", "RustDesk негізінде", "Based on RustDesk"),
            ("oinap.update.installed", "Обновлено до {0}", "{0} нұсқасына жаңартылды", "Updated to {0}"),
        ];
        for (key, ru, kk, en) in cases {
            assert_eq!(tr(key, "ru"), Some(ru), "{key} ru");
            assert_eq!(tr(key, "kk"), Some(kk), "{key} kk");
            assert_eq!(tr(key, "en"), Some(en), "{key} en");
        }
    }

    #[test]
    fn about_window_licence_keys() {
        assert_eq!(tr("oinap.about.license", "ru"), Some("Лицензия"));
        assert_eq!(tr("oinap.about.license", "kk"), Some("Лицензия"));
        assert_eq!(tr("oinap.about.license", "en"), Some("License"));
        assert_eq!(
            tr("oinap.about.fontLicense", "ru"),
            Some("Лицензия шрифта Golos Text (OFL-1.1)")
        );
        assert_eq!(
            tr("oinap.about.fontLicense", "kk"),
            Some("Golos Text қаріп лицензиясы (OFL-1.1)")
        );
        assert_eq!(
            tr("oinap.about.fontLicense", "en"),
            Some("Golos Text font licence (OFL-1.1)")
        );
    }

    #[test]
    fn brand_replaces_rustdesk_everywhere() {
        assert_eq!(brand("About RustDesk"), "About Oinap Remote");
        assert_eq!(
            brand("RustDesk and RustDesk"),
            "Oinap Remote and Oinap Remote"
        );
        assert_eq!(brand("no brand here"), "no brand here");
    }

    #[test]
    fn translate_prefers_ours_and_brands_upstream() {
        let upstream = |k: &str| format!("upstream {k} RustDesk");
        assert_eq!(translate("oinap.viewOnly", "kk", upstream), "Тек көру");
        assert_eq!(
            translate("Welcome", "en", upstream),
            "upstream Welcome Oinap Remote"
        );
    }

    #[test]
    fn only_the_about_line_names_upstream() {
        for lang in ["ru", "kk", "en"] {
            for (key, text) in entries(lang) {
                if key == "oinap.about.basedOn" {
                    assert!(text.contains("RustDesk"), "{key} {lang}");
                } else {
                    assert!(!text.contains("RustDesk"), "{key} {lang}: {text}");
                }
            }
        }
    }

    /// The string literals of an upstream table file, in order. `//` comments are skipped.
    fn literals(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '/' if chars.peek() == Some(&'/') => {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
                '"' => {
                    let mut text = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => text.push('\n'),
                                Some('t') => text.push('\t'),
                                Some(other) => text.push(other),
                                None => break,
                            },
                            other => text.push(other),
                        }
                    }
                    out.push(text);
                }
                _ => {}
            }
        }
        out
    }

    /// (key, value) pairs of `work/src/lang/<file>`, or `None` in the overlay-only checkout.
    fn upstream_table(file: &str) -> Option<Vec<(String, String)>> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../src/lang")
            .join(file);
        let source = std::fs::read_to_string(path).ok()?;
        let lits = literals(&source);
        assert_eq!(lits.len() % 2, 0, "{file}: odd number of literals");
        Some(
            lits.chunks(2)
                .map(|p| (p[0].clone(), p[1].clone()))
                .collect(),
        )
    }

    #[test]
    fn upstream_translations_never_show_rustdesk() {
        // Runs inside the applied tree (cargo test -p oinap in work/), where upstream's tables are.
        let (Some(ru), Some(kz), Some(en)) = (
            upstream_table("ru.rs"),
            upstream_table("kz.rs"),
            upstream_table("en.rs"),
        ) else {
            eprintln!("upstream tables not found (overlay-only checkout), skipping");
            return;
        };
        let table_of = |pairs: &[(String, String)]| -> BTreeMap<String, String> {
            pairs.iter().cloned().collect()
        };
        let tables = [
            ("ru", table_of(&ru)),
            ("kk", table_of(&kz)),
            ("en", table_of(&en)),
        ];
        let english = &tables[2].1;
        // Every key of the three tables, in every language: a language without its own text
        // falls back to English and then to the key, which can name RustDesk too.
        let keys: std::collections::BTreeSet<&String> =
            tables.iter().flat_map(|(_, t)| t.keys()).collect();
        assert!(keys.len() > 400, "parsed {} keys", keys.len());
        let mut named = 0;
        for (lang, table) in &tables {
            for key in &keys {
                // Upstream's lookup: this table, then English, then the key itself.
                let upstream = |_: &str| {
                    [table.get(*key), english.get(*key)]
                        .into_iter()
                        .flatten()
                        .find(|s| !s.is_empty())
                        .map_or_else(|| (*key).clone(), |s| s.clone())
                };
                if upstream(key).contains("RustDesk") {
                    named += 1;
                }
                let shown = translate(key, lang, upstream);
                assert!(!shown.contains("RustDesk"), "{lang} {key}: {shown}");
            }
        }
        assert!(
            named > 30,
            "the test must see upstream text that names RustDesk"
        );
    }
}

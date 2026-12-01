//! Translations, shared by the web console (it imports the same `locales/*.json`) and the desktop
//! app, so a text reads the same everywhere.
//!
//! The English text is the key: `t(Lang::De, "Sync now")`. A language file maps it to the
//! translation; a missing one falls back to English. Placeholders are `{name}`. A text with a
//! number has its forms in an object: `"{n} game": {"one": "{n} Spiel", "other": "{n} Spiele"}`.
//!
//! Texts the server and the sync engine write in English (activity, checkpoint labels, messages)
//! are matched against [`messages`] and translated with their parts kept.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Lang {
    #[default]
    En,
    De,
    Es,
    Fr,
    It,
    PtBr,
}

impl Lang {
    pub const ALL: [Lang; 6] = [Lang::En, Lang::De, Lang::Es, Lang::Fr, Lang::It, Lang::PtBr];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::It => "it",
            Lang::PtBr => "pt-BR",
        }
    }

    /// The language's own name, as people look for it in a list.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::Es => "Español",
            Lang::Fr => "Français",
            Lang::It => "Italiano",
            Lang::PtBr => "Português (Brasil)",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code().eq_ignore_ascii_case(code))
    }

    /// From a locale such as `de_DE.UTF-8`, `de-AT`, `pt_BR` or `es-MX`. Any Portuguese is pt-BR.
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let base = locale.split(['.', '@']).next().unwrap_or("").replace('_', "-").to_ascii_lowercase();
        match base.split('-').next().unwrap_or("") {
            "en" => Some(Lang::En),
            "de" => Some(Lang::De),
            "es" => Some(Lang::Es),
            "fr" => Some(Lang::Fr),
            "it" => Some(Lang::It),
            "pt" => Some(Lang::PtBr),
            _ => None,
        }
    }

    /// The first supported language of a list (best first), else English.
    pub fn guess<'a>(locales: impl IntoIterator<Item = &'a str>) -> Lang {
        locales.into_iter().find_map(Lang::from_locale).unwrap_or_default()
    }

    /// This process's language from the usual variables (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`,
    /// `LANG`). Apps on Windows and macOS ask the system and pass it to [`Lang::guess`].
    pub fn from_env() -> Lang {
        let mut list: Vec<String> = Vec::new();
        if let Ok(v) = std::env::var("LANGUAGE") {
            list.extend(v.split(':').map(String::from));
        }
        for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(v) = std::env::var(k) {
                list.push(v);
            }
        }
        Lang::guess(list.iter().map(String::as_str).filter(|l| !l.is_empty() && *l != "C" && *l != "POSIX"))
    }

    /// Plural form for a number: "one" or "other".
    fn plural(self, n: u64) -> &'static str {
        let one = match self {
            Lang::Fr | Lang::PtBr => n <= 1,
            _ => n == 1,
        };
        if one { "one" } else { "other" }
    }
}

const FILES: [(Lang, &str); 5] = [
    (Lang::De, include_str!("../locales/de.json")),
    (Lang::Es, include_str!("../locales/es.json")),
    (Lang::Fr, include_str!("../locales/fr.json")),
    (Lang::It, include_str!("../locales/it.json")),
    (Lang::PtBr, include_str!("../locales/pt-BR.json")),
];

fn catalog(lang: Lang) -> Option<&'static HashMap<String, Value>> {
    static CATALOGS: OnceLock<HashMap<Lang, HashMap<String, Value>>> = OnceLock::new();
    CATALOGS
        .get_or_init(|| {
            FILES.iter().map(|(l, json)| (*l, serde_json::from_str(json).expect("valid language file"))).collect()
        })
        .get(&lang)
}

fn fill(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Whether `lang` has a text for `key`. It may read the same as the English one ("Server").
pub fn has(lang: Lang, key: &str) -> bool {
    catalog(lang).is_some_and(|c| c.contains_key(key))
}

/// A text in `lang`.
pub fn t(lang: Lang, key: &str) -> String {
    tf(lang, key, &[])
}

/// A text with placeholders: `tf(lang, "Version {v} is ready", &[("v", "1.2")])`.
pub fn tf(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let text = match catalog(lang).and_then(|c| c.get(key)) {
        Some(Value::String(s)) => s.as_str(),
        Some(Value::Object(forms)) => forms.get("other").and_then(Value::as_str).unwrap_or(key),
        _ => key,
    };
    fill(text, args)
}

/// A text with a number: `tn(lang, n, "{n} game", "{n} games", &[])`. `{n}` is the number.
pub fn tn(lang: Lang, n: u64, one: &str, other: &str, args: &[(&str, &str)]) -> String {
    let form = lang.plural(n);
    let text = match catalog(lang).and_then(|c| c.get(one)) {
        Some(Value::Object(forms)) => forms.get(form).or_else(|| forms.get("other")).and_then(Value::as_str).unwrap_or(one),
        Some(Value::String(s)) => s.as_str(),
        _ if n == 1 => one,
        _ => other,
    };
    let n = n.to_string();
    let mut all = vec![("n", n.as_str())];
    all.extend_from_slice(args);
    fill(text, &all)
}

/// The English texts the server and the sync engine write, with their parts as placeholders
/// (`locales/messages.json`, also read by the web console). [`message`] finds the one a text was
/// made from and translates it.
pub fn messages() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../locales/messages.json")).expect("valid messages.json"))
}

/// Splits `text` along `template`'s placeholders. `None` when it was not made from it.
fn match_template<'a>(template: &'a str, text: &str) -> Option<Vec<(&'a str, String)>> {
    // Literal pieces and placeholder names, in order.
    let mut parts: Vec<(bool, &str)> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}')? + start;
        parts.push((false, &rest[..start]));
        parts.push((true, &rest[start + 1..end]));
        rest = &rest[end + 1..];
    }
    parts.push((false, rest));

    let mut args = Vec::new();
    let mut pos = 0usize;
    let mut i = 0usize;
    while i < parts.len() {
        let (is_arg, piece) = parts[i];
        if !is_arg {
            if !text[pos..].starts_with(piece) {
                return None;
            }
            pos += piece.len();
            i += 1;
            continue;
        }
        // A placeholder runs until the next literal piece (the last one: to the end).
        let next = parts.get(i + 1).map(|p| p.1).unwrap_or("");
        let end = if i + 2 >= parts.len() && next.is_empty() {
            text.len()
        } else if i + 2 >= parts.len() {
            // The last literal must end the text.
            if !text.ends_with(next) || text.len() < pos + next.len() {
                return None;
            }
            text.len() - next.len()
        } else {
            pos + text[pos..].find(next)?
        };
        if end <= pos {
            return None;
        }
        args.push((piece, text[pos..end].to_string()));
        pos = end;
        i += 1;
    }
    (pos == text.len()).then_some(args)
}

/// Translates a text the server or the sync engine wrote in English. Its parts (names, titles,
/// dates) stay as they are, and translated themselves when they are messages too.
pub fn message(lang: Lang, text: &str) -> String {
    if lang == Lang::En {
        return text.to_string();
    }
    for template in messages() {
        if let Some(args) = match_template(template, text) {
            let args: Vec<(&str, String)> =
                args.into_iter().map(|(k, v)| (k, if k == "label" { message(lang, &v) } else { v })).collect();
            let refs: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
            return tf(lang, template, &refs);
        }
    }
    t(lang, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_guessed_from_locales() {
        assert_eq!(Lang::from_locale("de_DE.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::from_locale("de-AT"), Some(Lang::De));
        assert_eq!(Lang::from_locale("pt_PT"), Some(Lang::PtBr));
        assert_eq!(Lang::from_locale("es-419"), Some(Lang::Es));
        assert_eq!(Lang::from_locale("ja_JP"), None);
        assert_eq!(Lang::guess(["ja-JP", "fr-CA", "en"]), Lang::Fr);
        assert_eq!(Lang::guess(["ja-JP"]), Lang::En);
        assert_eq!(Lang::from_code("pt-br"), Some(Lang::PtBr));
    }

    #[test]
    fn texts_and_numbers() {
        assert_eq!(t(Lang::En, "Sync now"), "Sync now");
        assert_eq!(t(Lang::De, "No such text at all"), "No such text at all");
        assert_eq!(tn(Lang::En, 1, "{n} game", "{n} games", &[]), "1 game");
        assert_eq!(tn(Lang::En, 3, "{n} game", "{n} games", &[]), "3 games");
        assert_eq!(tn(Lang::De, 3, "{n} game", "{n} games", &[]), "3 Spiele");
        assert_eq!(tn(Lang::De, 1, "{n} game", "{n} games", &[]), "1 Spiel");
        // French counts 0 as one.
        assert_eq!(tn(Lang::Fr, 0, "{n} game", "{n} games", &[]), "0 jeu");
    }

    #[test]
    fn server_texts_are_translated_with_their_parts() {
        let de = message(Lang::De, "Steam Deck downloaded the latest save (Lichii)");
        assert!(de.contains("Steam Deck") && de.contains("Lichii") && !de.contains("downloaded"), "{de}");
        let nested = message(Lang::De, "Restored checkpoint from 01.12.2026 17:26; devices will download it on their next sync");
        assert!(nested.contains("01.12.2026 17:26") && !nested.contains("Restored"), "{nested}");
        // Not one of them: as it is.
        assert_eq!(message(Lang::De, "Before the final boss"), "Before the final boss");
        assert_eq!(message(Lang::En, "Disconnected Steam"), "Disconnected Steam");
    }

    #[test]
    fn templates_match_only_what_they_made() {
        assert_eq!(match_template("Found {game} ({source})", "Found Hades (Steam)").unwrap(), vec![("game", "Hades".to_string()), ("source", "Steam".to_string())]);
        assert!(match_template("Found {game} ({source})", "Found Hades").is_none());
        assert!(match_template("Disconnected Steam", "Disconnected Steam now").is_none());
        assert_eq!(match_template("Uploading {game}", "Uploading Zelda (Rev 1)").unwrap()[0].1, "Zelda (Rev 1)");
    }

    /// Every language file: valid, only known plural forms, and the same placeholders as English.
    #[test]
    fn language_files_keep_the_placeholders() {
        fn names(s: &str) -> Vec<String> {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split('}').next()).map(String::from).collect();
            v.sort();
            v.dedup();
            v
        }
        for (lang, json) in FILES {
            let c: HashMap<String, Value> = serde_json::from_str(json).unwrap_or_else(|e| panic!("{}: {e}", lang.code()));
            for (key, value) in &c {
                let want = names(key);
                let texts: Vec<&str> = match value {
                    Value::String(s) => vec![s.as_str()],
                    Value::Object(forms) => {
                        assert!(forms.keys().all(|f| f == "one" || f == "other"), "{}: {key}", lang.code());
                        forms.values().filter_map(Value::as_str).collect()
                    }
                    _ => panic!("{}: {key} is neither a text nor forms", lang.code()),
                };
                for text in texts {
                    let mut have = names(text);
                    // A form for one may say "one" instead of {n}.
                    if value.is_object() && !have.contains(&"n".to_string()) && want.contains(&"n".to_string()) {
                        have.push("n".into());
                        have.sort();
                    }
                    assert_eq!(have, want, "{}: {key:?} → {text:?}", lang.code());
                }
            }
        }
    }
}

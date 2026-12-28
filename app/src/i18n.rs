//! Textes de l'interface : un fichier par langue (`app/lang/<code>.json`, clé -> texte), intégré à l'exécutable.
//! Une clé absente d'une langue retombe sur l'anglais. Les emplacements `{nom}` sont remplacés par `trf` / `trn`.
//! Ajouter une langue : un fichier, une variante de `Lang` (dans `Lang::ALL`) et sa ligne dans `source`.
use crate::settings::Lang;
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;

fn source(lang: Lang) -> &'static str {
    match lang {
        Lang::Fr => include_str!("../lang/fr.json"),
        Lang::En => include_str!("../lang/en.json"),
        Lang::Pl => include_str!("../lang/pl.json"),
    }
}

fn table(lang: Lang) -> &'static HashMap<String, String> {
    static TABLES: OnceLock<Vec<(Lang, HashMap<String, String>)>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| Lang::ALL.iter().map(|&l| (l, serde_json::from_str(source(l)).unwrap_or_default())).collect());
    &tables.iter().find(|(l, _)| *l == lang).expect("langue absente de Lang::ALL").1
}

/// Le texte d'une clé. « ? » si aucune langue ne la connaît (les tests l'interdisent).
pub fn tr(lang: Lang, key: &str) -> &'static str {
    table(lang).get(key).or_else(|| table(Lang::En).get(key)).map(String::as_str).unwrap_or("?")
}

/// `tr` avec des valeurs : `trf(lang, "x.in_days", &[("n", &3)])` remplace `{n}`.
pub fn trf(lang: Lang, key: &str, args: &[(&str, &dyn Display)]) -> String {
    fill(tr(lang, key), args)
}

/// Comme `trf`, en choisissant la forme du pluriel selon `n` : `<key>.one`, `<key>.few` (polonais) ou `<key>.other`.
pub fn trn(lang: Lang, key: &str, n: i64, args: &[(&str, &dyn Display)]) -> String {
    trf(lang, &format!("{key}.{}", plural_form(lang, n)), args)
}

fn plural_form(lang: Lang, n: i64) -> &'static str {
    match lang {
        Lang::Fr if n <= 1 => "one",
        Lang::En | Lang::Pl if n == 1 => "one",
        // polonais : 2-4, 22-24, 32-34... mais pas 12-14
        Lang::Pl if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => "few",
        _ => "other",
    }
}

/// Détail d'une erreur gardée en texte : « clé » ou « clé|valeur » (la valeur remplace `{value}`) est traduit,
/// un message du système passe tel quel.
pub fn detail(lang: Lang, text: &str) -> String {
    let (key, value) = text.split_once('|').unwrap_or((text, ""));
    match table(lang).get(key) {
        Some(template) => fill(template, &[("value", &value)]),
        None => text.to_string(),
    }
}

/// Remplacement en une passe : une valeur qui contient des accolades n'est pas relue. Un nom inconnu reste tel quel.
fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open + 1..].find('}') else { break };
        let end = open + 1 + len;
        out.push_str(&rest[..open]);
        match args.iter().find(|(name, _)| *name == &rest[open + 1..end]) {
            Some((_, value)) => {
                let _ = write!(out, "{value}");
            }
            None => out.push_str(&rest[open..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 1234567.8 -> « 1 234 568 » (fr) / « 1,234,568 » (en)
pub fn fmt_int(lang: Lang, v: f64) -> String {
    let neg = v < 0.0;
    let n = v.abs().round() as u64;
    let digits = n.to_string();
    let sep = tr(lang, "fmt.thousands");
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

pub fn fmt_dec(lang: Lang, v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    s.replace('.', tr(lang, "fmt.decimal"))
}

/// Le signe « % » tel qu'il suit un nombre : précédé d'une espace (français, anglais) ou collé (polonais).
pub fn percent(lang: Lang) -> &'static str {
    tr(lang, "fmt.percent")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn numbers() {
        assert_eq!(fmt_int(Lang::Fr, 1234567.8), "1 234 568");
        assert_eq!(fmt_int(Lang::En, -171818.19), "-171,818");
        assert_eq!(fmt_dec(Lang::Fr, 6.6, 1), "6,6");
    }

    #[test]
    fn keys_exist() {
        assert_eq!(tr(Lang::Fr, "nav.farm"), "Ferme");
        assert_eq!(tr(Lang::En, "nav.farm"), "Farm");
        assert_eq!(tr(Lang::En, "no.such.key"), "?");
    }

    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(fill("{a} et {b} {c}", &[("a", &"{b}"), ("b", &2)]), "{b} et 2 {c}");
        assert_eq!(fill("reste { ouvert", &[]), "reste { ouvert");
    }

    #[test]
    fn error_details_are_translated_when_they_are_ours() {
        assert_eq!(detail(Lang::En, "mapimg.truncated"), "truncated file");
        assert_eq!(detail(Lang::Fr, "mapimg.not_square|64×32"), "image 64×32 : une image carrée est attendue");
        assert_eq!(detail(Lang::En, "disk I/O error | code 10"), "disk I/O error | code 10");
    }

    #[test]
    fn plural_forms() {
        let forms = |lang| [0, 1, 2, 4, 5, 12, 14, 21, 22, 25, 102].map(|n| plural_form(lang, n)).join(" ");
        assert_eq!(forms(Lang::Fr), "one one other other other other other other other other other");
        assert_eq!(forms(Lang::En), "other one other other other other other other other other other");
        assert_eq!(forms(Lang::Pl), "other one few few other other other other few other few");
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(name, _)| name)).collect()
    }

    /// Chaque fichier se lit, a les mêmes clés que l'anglais (plus `.few` pour chaque pluriel en polonais) et les mêmes
    /// emplacements `{nom}`.
    #[test]
    fn every_language_matches_english() {
        let en: HashMap<String, String> = serde_json::from_str(source(Lang::En)).expect("en.json");
        assert!(!en.is_empty());
        for lang in Lang::ALL {
            let other: HashMap<String, String> = serde_json::from_str(source(lang)).unwrap_or_else(|e| panic!("{lang:?} : {e}"));
            let mut expected: BTreeSet<String> = en.keys().cloned().collect();
            if lang == Lang::Pl {
                let plurals: Vec<String> = en.keys().filter_map(|k| k.strip_suffix(".one")).map(|base| format!("{base}.few")).collect();
                expected.extend(plurals);
            }
            let found: BTreeSet<String> = other.keys().cloned().collect();
            let missing: Vec<_> = expected.difference(&found).collect();
            let extra: Vec<_> = found.difference(&expected).collect();
            assert!(missing.is_empty() && extra.is_empty(), "{lang:?} : manquantes {missing:?}, en trop {extra:?}");
            for (k, v) in &other {
                let reference = k.strip_suffix(".few").map_or_else(|| k.clone(), |base| format!("{base}.other"));
                assert_eq!(placeholders(v), placeholders(&en[&reference]), "{lang:?} : emplacements de « {k} »");
            }
        }
    }

    fn sources(dir: &std::path::Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                out.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }

    /// Les clés écrites dans le code existent, et aucune clé des fichiers n'est orpheline.
    #[test]
    fn keys_used_by_the_code_exist_and_none_is_left_over() {
        let mut code = String::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut code);
        let en: HashMap<String, String> = serde_json::from_str(source(Lang::En)).unwrap();
        let namespaces: BTreeSet<&str> = en.keys().filter_map(|k| k.split('.').next()).collect();
        let literals: BTreeSet<&str> = code.split('"').collect();
        let is_key = |l: &str| {
            l.split_once('.').is_some_and(|(ns, rest)| namespaces.contains(ns) && !rest.is_empty())
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
                && ![".json", ".xml", ".png", ".log", ".txt", ".exe", ".zip", ".tmp"].iter().any(|x| l.ends_with(x))
        };
        let unknown: Vec<_> = literals.iter().filter(|l| is_key(l) && !en.contains_key(**l) && !en.contains_key(&format!("{l}.other"))).collect();
        assert!(unknown.is_empty(), "clés utilisées mais absentes : {unknown:?}");
        let plural = |k: &str| k.strip_suffix(".one").or_else(|| k.strip_suffix(".other")).is_some_and(|b| literals.contains(b));
        let orphans: BTreeSet<_> = en.keys().filter(|k| !k.starts_with("lang.") && !k.starts_with("fmt.") && !literals.contains(k.as_str()) && !plural(k)).collect();
        assert!(orphans.is_empty(), "clés jamais utilisées : {orphans:?}");
    }
}

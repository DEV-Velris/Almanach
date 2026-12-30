//! Règles d'alerte calculées à partir du dernier instantané des données du mod.
use crate::data::*;
use crate::i18n::{fmt_dec, fmt_int, tr, trf, trn};
use crate::settings::{Lang, Rules};
use serde_json::Value;

/// pH optimal de Precision Farming par type de sol 1..4 (aide en jeu : sable glaiseux, glaise sableuse, glaise, argile limoneuse).
pub const PH_OPTIMUM: [f64; 4] = [6.0, 6.5, 6.75, 7.0];

/// pH à viser sur un champ : moyenne des optimums, pondérée par les points relevés sur chaque sol (`soilCounts`, mod 1.3.7+) ;
/// avec un mod plus ancien, l'optimum du sol dominant. `None` si aucun sol n'est connu : pas d'alerte.
pub fn ph_target(pf: &Value) -> Option<f64> {
    if let Some(counts) = pf.get("soilCounts").and_then(Value::as_array) {
        let (mut sum, mut n) = (0.0, 0.0);
        for (opt, c) in PH_OPTIMUM.iter().zip(counts) {
            let c = c.as_f64().unwrap_or(0.0);
            sum += opt * c;
            n += c;
        }
        if n > 0.0 {
            return Some(sum / n);
        }
    }
    let soil = f(pf, "soilType") as usize;
    PH_OPTIMUM.get(soil.checked_sub(1)?).copied()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    Info = 0,
    Warn = 1,
    Critical = 2,
}

impl Severity {
    pub fn from_i64(v: i64) -> Self {
        match v {
            2 => Severity::Critical,
            1 => Severity::Warn,
            _ => Severity::Info,
        }
    }
}

/// Une alerte : le texte est construit à l'affichage (donc dans la langue choisie), seuls type/objet/valeur sont mémorisés.
#[derive(Clone, Debug)]
pub struct Alert {
    pub severity: Severity,
    /// harvest, ph, weeds, food, water, straw, contract, fuel, silo
    pub kind: String,
    /// identifiant stable de l'objet (numéro de champ, id du bâtiment...)
    pub id: String,
    /// nom affiché de l'objet
    pub subject: String,
    pub value: f64,
    /// précision (culture, nombre d'animaux...)
    pub detail: String,
}

/// Ordre de priorité : gravité décroissante, puis le type le plus pressé (un contrat a une échéance, un champ prêt peut attendre),
/// puis dans un même type le plus urgent d'abord (heures restantes, niveau le plus bas, remplissage le plus haut, herbes les plus étendues),
/// enfin l'identifiant comparé comme un nombre (champ 9 avant champ 10).
pub fn urgency_cmp(a: &Alert, b: &Alert) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn rank(kind: &str) -> u8 {
        match kind {
            "contract" | "loan" => 0,
            "food" | "water" | "fooddays" | "waterdays" => 1,
            "straw" => 2,
            "fuel" => 3,
            "production" => 4,
            "prodin" | "prodout" => 5,
            "silo" => 6,
            "ph" => 7,
            "weeds" => 8,
            "rain" => 8,
            "harvest" => 9,
            _ => 10,
        }
    }
    // valeur « plus petit = plus urgent » à l'intérieur d'un type
    fn urgency(a: &Alert) -> f64 {
        match a.kind.as_str() {
            "silo" | "weeds" => -a.value,
            "harvest" => 0.0,
            _ => a.value,
        }
    }
    fn num(id: &str) -> Option<i64> {
        id.parse().ok()
    }
    b.severity
        .cmp(&a.severity)
        .then(rank(&a.kind).cmp(&rank(&b.kind)))
        .then(urgency(a).partial_cmp(&urgency(b)).unwrap_or(Ordering::Equal))
        .then_with(|| match (num(&a.id), num(&b.id)) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => a.id.cmp(&b.id),
        })
}

impl Alert {
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, self.id)
    }

    pub fn title(&self, lang: Lang) -> String {
        title_for(lang, &self.kind, &self.subject, self.value)
    }

    /// champs, animaux, machines, contrats, stockage
    pub fn category(&self) -> &'static str {
        category_of(&self.kind)
    }
}

pub fn category_of(kind: &str) -> &'static str {
    match kind {
        "harvest" | "ph" | "weeds" | "rain" => "fields",
        "food" | "water" | "straw" | "fooddays" | "waterdays" => "animals",
        "contract" => "contracts",
        "fuel" => "machines",
        "silo" | "bunker" => "storage",
        "production" | "prodin" | "prodout" => "productions",
        "loan" => "finances",
        "demand" => "market",
        _ => "other",
    }
}

pub fn title_for(lang: Lang, kind: &str, subject: &str, value: f64) -> String {
    // « nom : texte (x %) »
    let percent = |key: &str| trf(lang, key, &[("name", &subject), ("pct", &format!("{value:.0}"))]);
    match kind {
        "harvest" => trf(lang, "alerts.harvest", &[("id", &subject)]),
        "ph" => trf(lang, "alerts.ph", &[("id", &subject), ("ph", &fmt_dec(lang, value, 2))]),
        "weeds" => trf(lang, "alerts.weeds", &[("id", &subject), ("pct", &format!("{value:.0}"))]),
        "food" => percent("alerts.food"),
        "water" => percent("alerts.water"),
        "straw" => percent("alerts.straw"),
        // value = jours de jeu restants au rythme de consommation du jeu
        "fooddays" | "waterdays" => {
            let left = if value < 1.0 { format!("≈ {} h", (value * 24.0).round().max(1.0) as i64) } else { trf(lang, "alerts.about_days", &[("n", &(value.round() as i64))]) };
            trf(lang, if kind == "fooddays" { "alerts.food_days" } else { "alerts.water_days" }, &[("name", &subject), ("left", &left)])
        }
        "contract" => trf(lang, "alerts.contract", &[("name", &subject), ("hours", &format!("{value:.0}"))]),
        "fuel" => percent("alerts.fuel"),
        "silo" => percent("alerts.silo"),
        // subject = « prélèvement|heures de jeu avant le changement de période|1 si le solde est insuffisant » ; value = solde
        "loan" => {
            let mut p = subject.split('|');
            let due: f64 = p.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let hours: f64 = p.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let short = p.next() == Some("1");
            let when = if hours < 24.0 { format!("{} h", hours.ceil() as i64) } else { trf(lang, "alerts.days", &[("n", &((hours / 24.0).ceil() as i64))]) };
            let (due_s, money_s) = (fmt_int(lang, due), fmt_int(lang, value));
            trf(lang, if short { "alerts.loan_short" } else { "alerts.loan_tight" }, &[("due", &due_s), ("when", &when), ("money", &money_s)])
        }
        // subject = « silo|produit » ; la fermentation est terminée, il suffit d'ouvrir le silo
        "bunker" => {
            let mut p = subject.split('|');
            let (silo, product) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
            let what = if product.is_empty() { String::new() } else { format!(" ({product})") };
            trf(lang, "alerts.bunker", &[("silo", &silo), ("what", &what)])
        }
        // subject = « acheteur|produit » ; value = multiplicateur de prix (0 si inconnu)
        "demand" => {
            let mut p = subject.split('|');
            let (station, product) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
            let mult = if value > 0.0 { format!(" (×{})", fmt_dec(lang, value, 2)) } else { String::new() };
            trf(lang, "alerts.demand", &[("product", &product), ("station", &station), ("mult", &mult)])
        }
        // subject = « heure d'horloge de l'averse|champs prêts séparés par des virgules » ; value = heures avant l'averse
        "rain" => {
            let mut p = subject.split('|');
            let hour = p.next().unwrap_or("");
            let ids: Vec<&str> = p.next().unwrap_or("").split(',').filter(|x| !x.is_empty()).collect();
            let shown = ids.iter().take(4).copied().collect::<Vec<_>>().join(", ");
            let more = if ids.len() > 4 { format!(" +{}", ids.len() - 4) } else { String::new() };
            let n = value.round() as i64;
            // le singulier vaut aussi pour une liste vide, dans toutes les langues
            trn(lang, "alerts.rain", ids.len() as i64, &[("hour", &hour), ("hours", &n), ("shown", &shown), ("more", &more)])
        }
        // value : pourcentage restant (stock d'entrée) / pourcentage de place restante (sortie)
        "prodin" => percent("alerts.input_low"),
        "prodout" => percent("alerts.output_full"),
        // value : 1 entrée manquante, 2 sortie pleine, autre = arrêtée sans raison connue
        "production" => {
            let key = match value as i64 {
                1 => "alerts.stopped_input",
                2 => "alerts.stopped_output",
                _ => "alerts.stopped",
            };
            trf(lang, key, &[("name", &subject)])
        }
        _ => subject.to_string(),
    }
}

/// État des mauvaises herbes d'un champ. Dans le jeu, la carte des herbes contient des ÉTATS par point (maps_weed.xml) :
/// 0 aucune, 1-2 naissantes, 3 petites, 4 moyennes, 5 grandes, 6 affaiblies par la herse étrille, 7/8/9 flétries après
/// un passage d'herbicide. On lit l'histogramme `weedStates` du mod (v0.3.7.0+) ; avec un export plus ancien (moyenne des
/// états seulement) on déduit : moyenne >= 6,5 = traitées, entre 2,5 et 6,5 = vivantes sur tout le champ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weeds {
    /// part (0..1) des points avec des herbes vivantes (états 3 à 6)
    pub active: f64,
    /// part (0..1) des points avec des herbes flétries par l'herbicide (états 7 à 9)
    pub treated: f64,
    /// état vivant dominant : 3 petites, 4 moyennes, 5 grandes, 6 affaiblies ; 0 si aucune
    pub dominant: u8,
    /// false = estimation faite à partir de la moyenne (ancien export)
    pub exact: bool,
    /// part (0..1) des points aux états vivants 3, 4, 5, 6 (petites, moyennes, grandes, affaiblies)
    pub shares: [f64; 4],
}

impl Weeds {
    /// Part (0..1) du champ avec des herbes vivantes d'un stade >= `min` (3 petites … 6 affaiblies).
    /// Ancien export (moyenne seulement, `exact` faux) : tout ou rien selon le stade dominant.
    pub fn active_from(&self, min: u8) -> f64 {
        let min = min.clamp(3, 6);
        if self.exact {
            self.shares[(min - 3) as usize..].iter().sum()
        } else if self.dominant >= min {
            self.active
        } else {
            0.0
        }
    }
}

/// Le jeu définit par culture si elle « plante » des mauvaises herbes (`seeding#plantsWeed`, exporté par le mod en `plantsWeed`).
/// Pour l'herbe de prairie de la carte Le Mechet (`fieldGrass.xml`) c'est `false` : ses herbes ne comptent pas.
/// Export plus ancien sans ce champ : on ne connaît que FIELDGRASS (lu dans le fichier de la carte).
pub fn weeds_apply(field: &Value) -> bool {
    field.get("plantsWeed").and_then(Value::as_bool).unwrap_or_else(|| field.get("crop").and_then(Value::as_str) != Some("FIELDGRASS"))
}

pub fn weeds(field: &Value) -> Weeds {
    if !weeds_apply(field) {
        return Weeds { active: 0.0, treated: 0.0, dominant: 0, exact: true, shares: [0.0; 4] };
    }
    if let Some(h) = field.get("weedStates").and_then(Value::as_array) {
        let c: Vec<f64> = h.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
        let total: f64 = c.iter().sum();
        if total > 0.0 {
            let get = |i: usize| c.get(i).copied().unwrap_or(0.0);
            let active: f64 = (3..=6).map(get).sum::<f64>() / total;
            let treated: f64 = (7..=9).map(get).sum::<f64>() / total;
            let mut dominant = 0u8;
            let mut best = 0.0;
            for st in 3..=6usize {
                if get(st) > best {
                    best = get(st);
                    dominant = st as u8;
                }
            }
            let shares = [get(3) / total, get(4) / total, get(5) / total, get(6) / total];
            return Weeds { active, treated, dominant, exact: true, shares };
        }
    }
    let m = field.get("soil").map(|s| f(s, "weed")).unwrap_or(0.0);
    if m >= 6.5 {
        Weeds { active: 0.0, treated: 1.0, dominant: 0, exact: false, shares: [0.0; 4] }
    } else if m >= 2.5 {
        Weeds { active: 1.0, treated: 0.0, dominant: m.round().clamp(3.0, 6.0) as u8, exact: false, shares: [0.0; 4] }
    } else {
        Weeds { active: 0.0, treated: 0.0, dominant: 0, exact: false, shares: [0.0; 4] }
    }
}

/// Aucune culture à protéger : champ vide ou déjà récolté. Un champ flétri n'en fait pas partie.
pub fn is_idle(field: &Value) -> bool {
    !b(field, "withered") && (s(field, "crop").is_empty() || crate::pages::fields::past_harvest(field))
}

pub fn weed_level_name(lang: Lang, dominant: u8) -> &'static str {
    match dominant {
        3 => tr(lang, "alerts.weed_small"),
        4 => tr(lang, "alerts.weed_medium"),
        5 => tr(lang, "alerts.weed_large"),
        6 => tr(lang, "alerts.weed_weakened"),
        _ => "",
    }
}

/// Un champ est un pâturage s'il est à moins de 60 m d'un bâtiment d'animaux (règle validée avec l'auteur, champ 136).
pub fn is_pasture(field: &Value, husbandries: &[Value]) -> bool {
    // une plantation n'a pas de position et n'est jamais un pâturage
    if b(field, "plantation") {
        return false;
    }
    // sans position (sauvegarde lue sans la carte), rien à comparer
    if field.get("x").is_none() {
        return false;
    }
    let (x, z) = (f(field, "x"), f(field, "z"));
    husbandries.iter().any(|h| {
        let (hx, hz) = (f(h, "x"), f(h, "z"));
        h.get("x").is_some() && ((x - hx).powi(2) + (z - hz).powi(2)).sqrt() < 60.0
    })
}

/// Un même bâtiment peut contenir plusieurs stockages (ex. « Stockage de cultures racines » : 50 000 + 500 000 L) :
/// on les regroupe par identifiant, en additionnant niveaux et capacités par produit. Les autres types passent tels quels.
pub fn merged_silos(storage: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for si in arr(storage, "silos") {
        let mergeable = s(si, "kind") == "silo";
        let existing = if mergeable { out.iter_mut().find(|o| s(o, "kind") == "silo" && s(o, "id") == s(si, "id") && !s(si, "id").is_empty()) } else { None };
        match existing {
            None => out.push(si.clone()),
            Some(o) => {
                let cap = f(o, "capacity") + f(si, "capacity");
                // capacité par produit déjà présente dans o : on ajoute celle de si (ou sa capacité totale s'il est vide)
                let mut contents: Vec<Value> = arr(o, "contents").to_vec();
                let o_total_cap = f(o, "capacity");
                for c in arr(si, "contents") {
                    let c_cap = if f(c, "capacity") > 0.0 { f(c, "capacity") } else { f(si, "capacity") };
                    if let Some(m) = contents.iter_mut().find(|m| s(m, "fillType") == s(c, "fillType")) {
                        let lvl = f(m, "level") + f(c, "level");
                        let mc = if f(m, "capacity") > 0.0 { f(m, "capacity") } else { o_total_cap };
                        m["level"] = serde_json::json!(lvl);
                        m["capacity"] = serde_json::json!(mc + c_cap);
                    } else {
                        let mut n = c.clone();
                        // les stockages précédents n'avaient pas ce produit : on compte leur capacité
                        n["capacity"] = serde_json::json!(c_cap + o_total_cap);
                        contents.push(n);
                    }
                }
                // produits de o absents de si : si (vide pour eux) apporte sa capacité totale
                for m in contents.iter_mut() {
                    if !arr(si, "contents").iter().any(|c| s(c, "fillType") == s(m, "fillType")) {
                        let mc = if f(m, "capacity") > 0.0 { f(m, "capacity") } else { o_total_cap };
                        m["capacity"] = serde_json::json!(mc + f(si, "capacity"));
                    }
                }
                o["capacity"] = serde_json::json!(cap);
                o["contents"] = Value::Array(contents);
            }
        }
    }
    out
}

/// Remplissage d'un stockage en % : silos et bunkers en litres (le plus rempli de ses produits, avec la capacité propre à chaque produit
/// quand elle est connue) ; stockages d'objets (balles, palettes) en nombre d'objets (leur `capacity` est un nombre d'objets, pas des litres).
/// None si la donnée est incohérente (> 100,5 %).
pub fn silo_pct(si: &Value) -> Option<f64> {
    let cap = f(si, "capacity");
    if cap <= 0.0 {
        return None;
    }
    let pct = if s(si, "kind") == "objectStorage" {
        f(si, "stored") / cap * 100.0
    } else {
        arr(si, "contents").iter().map(|c| f(c, "level") / if f(c, "capacity") > 0.0 { f(c, "capacity") } else { cap } * 100.0).fold(0.0, f64::max)
    };
    if pct <= 100.5 {
        Some(pct)
    } else {
        None
    }
}

/// Alertes gardées pour une sauvegarde, les plus pressées d'abord : un fichier piégé ne doit pas remplir la base (une vraie ferme en a
/// quelques dizaines).
pub const MAX_SAVED: usize = 500;

/// Les alertes d'une sauvegarde : celles que son suivi a rangées dans sa base (sans les sourdines), ou calculées sur place tant que
/// cette base n'est pas ouverte.
pub fn of_save<'a>(snap: &Snapshot, hist: &'a crate::history::HistoryView, rules: &Rules) -> std::borrow::Cow<'a, [Alert]> {
    if hist.save_key.is_empty() { compute(snap, rules, &hist.ignored, &hist.prod_thr).into() } else { hist.current.as_slice().into() }
}

/// D'après une sauvegarde (`Snapshot::save`), une valeur inconnue est absente et ne donne aucune alerte ; les moteurs en marche n'y sont
/// pas, donc toutes les machines comptent pour le carburant.
pub fn compute(snap: &Snapshot, rules: &Rules, ignored_fields: &[String], prod_thr: &std::collections::HashMap<String, f64>) -> Vec<Alert> {
    let saved = snap.save.is_some();
    let mut out = Vec::new();
    let fields = snap.fields();
    let husb = list(snap.data("husbandries"));

    for fl in fields {
        let id = s(fl, "id");
        if is_pasture(fl, husb) || ignored_fields.iter().any(|i| i == id) {
            continue;
        }
        let crop = s(fl, "cropTitle").to_string();
        if rules.harvest && b(fl, "harvestReady") {
            out.push(Alert { severity: Severity::Info, kind: "harvest".into(), id: id.into(), subject: id.into(), value: 0.0, detail: crop.clone() });
        }
        let w = weeds(fl);
        // `unsure` : culture sans fiche, on ne sait ni si elle est récoltée ni si ses herbes comptent
        if rules.weeds && !b(fl, "unsure") && rules.weeds_warn(fl, &w) {
            out.push(Alert { severity: Severity::Warn, kind: "weeds".into(), id: id.into(), subject: id.into(), value: rules.weeds_share(&w) * 100.0, detail: crop.clone() });
        }
        // pH bas : seulement si Precision Farming a analysé le champ (≥ 0,99), sinon la valeur est masquée dans le jeu
        if let Some(pf) = fl.get("pf") {
            let ph = f(pf, "ph");
            if rules.ph && f(pf, "sampled") >= 0.99 && rules.ph_low(ph, ph_target(pf)) {
                out.push(Alert { severity: Severity::Warn, kind: "ph".into(), id: id.into(), subject: id.into(), value: ph, detail: crop.clone() });
            }
        }
    }

    for h in husb {
        let animals = f(h, "animals");
        let (name, id) = (s(h, "name"), s(h, "id"));
        // bâtiment que le joueur n'utilise pas pour des animaux (stockage...) : « husb:<id> » dans la liste des ignorés
        if animals <= 0.0 || ignored_fields.iter().any(|i| i.strip_prefix("husb:") == Some(id)) {
            continue;
        }
        // places inconnues : l'effectif seul
        let detail = if saved && h.get("maxAnimals").is_none() { (animals as i64).to_string() } else { format!("{} / {}", animals as i64, f(h, "maxAnimals") as i64) };
        let cap = f(h, "foodCapacity");
        let mut food_low = false;
        let mut water_low = false;
        if rules.food && cap > 0.0 {
            let pct = f(h, "foodTotal") / cap * 100.0;
            if pct < rules.food_min {
                food_low = true;
                out.push(Alert { severity: if pct < rules.food_min / 2.0 { Severity::Critical } else { Severity::Warn }, kind: "food".into(), id: id.into(), subject: name.into(), value: pct, detail: detail.clone() });
            }
        }
        // l'eau n'est exportée que pour les bâtiments à cuve (abreuvoir manuel) : pas d'alerte quand l'eau est automatique
        if let Some(w) = h.get("water") {
            let cap = f(w, "capacity");
            if rules.water && cap > 0.0 {
                let pct = f(w, "level") / cap * 100.0;
                if pct < rules.water_min {
                    water_low = true;
                    out.push(Alert { severity: if pct < rules.water_min / 2.0 { Severity::Critical } else { Severity::Warn }, kind: "water".into(), id: id.into(), subject: name.into(), value: pct, detail: detail.clone() });
                }
            }
        }
        // durée restante au rythme réel de consommation (mod 1.3.4+) : une seule alerte par bâtiment et par type,
        // celle du pourcentage passe devant si elle est déjà là
        if rules.days_left {
            let mut days_alert = |kind: &str, days: Option<f64>| {
                if let Some(d) = days.filter(|d| *d < rules.days_min) {
                    out.push(Alert { severity: if d < rules.days_min / 2.0 { Severity::Critical } else { Severity::Warn }, kind: kind.into(), id: id.into(), subject: name.into(), value: d, detail: detail.clone() });
                }
            };
            if !food_low && cap > 0.0 {
                days_alert("fooddays", crate::autonomy::flow_days(f(h, "foodTotal"), f(h, "foodPerDay")));
            }
            if !water_low {
                if let Some(w) = h.get("water") {
                    if f(w, "capacity") > 0.0 {
                        days_alert("waterdays", crate::autonomy::flow_days(f(w, "level"), f(h, "waterPerDay")));
                    }
                }
            }
        }
        if let Some(st) = h.get("straw") {
            let cap = f(st, "capacity");
            if rules.straw && cap > 0.0 {
                let pct = f(st, "level") / cap * 100.0;
                if pct < rules.straw_min {
                    out.push(Alert { severity: if pct < rules.straw_min / 2.0 { Severity::Critical } else { Severity::Warn }, kind: "straw".into(), id: id.into(), subject: name.into(), value: pct, detail });
                }
            }
        }
    }

    if rules.contract {
        for c in list(snap.data("contracts")) {
            // `unsure` : état que `trade.rs` ne connaît pas
            if b(c, "mine") && !b(c, "finished") && !b(c, "unsure") {
                let field = if saved && c.get("field").is_none() { String::new() } else { format!("#{}", f(c, "field") as i64) };
                let hours = f(c, "minutesLeft") / 60.0;
                if hours > 0.0 && hours < rules.contract_hours {
                    out.push(Alert { severity: if hours < 3.0 { Severity::Critical } else { Severity::Warn }, kind: "contract".into(), id: s(c, "id").into(), subject: s(c, "title").into(), value: hours.ceil(), detail: field });
                }
            }
        }
    }

    if rules.fuel {
        for v in list(snap.data("vehicles")) {
            if !saved && !b(v, "motorOn") {
                continue;
            }
            for fu in arr(v, "fuels") {
                if s(fu, "type") == "DIESEL" && f(fu, "capacity") > 0.0 {
                    let pct = f(fu, "level") / f(fu, "capacity") * 100.0;
                    if pct < rules.fuel_min {
                        out.push(Alert { severity: Severity::Warn, kind: "fuel".into(), id: s(v, "id").into(), subject: s(v, "name").into(), value: pct, detail: String::new() });
                    }
                }
            }
        }
    }

    if rules.silo {
        for si in &merged_silos(snap.data("storage")) {
            if let Some(pct) = silo_pct(si) {
                if pct > rules.silo_max {
                    out.push(Alert { severity: if pct > 98.0 { Severity::Critical } else { Severity::Warn }, kind: "silo".into(), id: s(si, "id").into(), subject: s(si, "name").into(), value: pct, detail: String::new() });
                }
            }
        }
    }
    out.extend(production_alerts(snap.data("productions"), rules, ignored_fields, prod_thr));
    if rules.loan_due {
        out.extend(loan_alert(snap, rules));
    }
    if rules.demand {
        out.extend(demand_alerts(snap));
    }
    if rules.bunker {
        out.extend(bunker_alerts(snap.data("storage")));
    }
    if rules.rain {
        let rain = rain_alert(snap, rules, &out);
        out.extend(rain);
    }
    out.sort_by(urgency_cmp);
    out
}

/// Une alerte (information) quand une averse commence dans moins de `rain_hours` heures alors que des champs sont prêts à récolter
/// (alertes « harvest » déjà calculées, donc hors pâturages et champs ignorés). Un seul identifiant (`rain:rain`) : le toast ne part
/// qu'une fois même si la liste des champs ou l'heure change. Pas d'alerte s'il pleut déjà (la prévision ne dit rien de mieux).
pub fn rain_alert(snap: &Snapshot, rules: &Rules, current: &[Alert]) -> Option<Alert> {
    let ids: Vec<&str> = current.iter().filter(|a| a.kind == "harvest").map(|a| a.id.as_str()).collect();
    if ids.is_empty() {
        return None;
    }
    let o = crate::weather::outlook(&crate::weather::slots(snap));
    let (ahead, hour) = o.rain_at?;
    if o.wet_now || ahead < 1 || ahead as f64 > rules.rain_hours {
        return None;
    }
    Some(Alert { severity: Severity::Info, kind: "rain".into(), id: "rain".into(), subject: format!("{hour}|{}", ids.join(",")), value: ahead as f64, detail: String::new() })
}

/// Silo-couloir dont la fermentation est terminée (`state == FERMENTED` dans l'export du mod, contenu non vide) : une alerte verte par silo,
/// tant que le silo n'est pas ouvert (état « vidange » ou vide : plus d'alerte). Le toast ne part qu'une fois, à l'apparition ;
/// la règle se coupe dans Alertes, et chaque alerte peut être mise en sourdine.
pub fn bunker_alerts(storage: &Value) -> Vec<Alert> {
    arr(storage, "silos")
        .iter()
        .filter(|si| s(si, "kind") == "bunkerSilo" && s(si, "state") == "FERMENTED")
        .filter_map(|si| {
            let c = arr(si, "contents").first()?;
            if f(c, "level") <= 0.0 {
                return None;
            }
            // sans produit : d'après une sauvegarde, celui d'un silo sans fiche est inconnu
            let product = if s(c, "fillType").is_empty() && si.get("sheet").is_some() { "" } else { s(c, "title") };
            Some(Alert { severity: Severity::Info, kind: "bunker".into(), id: s(si, "id").into(), subject: format!("{}|{product}", s(si, "name")), value: f(c, "level"), detail: String::new() })
        })
        .collect()
}

/// Une alerte (information, verte) par grande demande dont tu as le produit en stock : c'est le bon moment pour vendre.
pub fn demand_alerts(snap: &Snapshot) -> Vec<Alert> {
    crate::pages::market::great_demands(snap)
        .into_iter()
        .filter(|d| d.stock > 0.0)
        .map(|d| Alert { severity: Severity::Info, kind: "demand".into(), id: format!("{}|{}", d.station, d.fill), subject: format!("{}|{}", d.station, d.title), value: d.multiplier.unwrap_or(0.0), detail: String::new() })
        .collect()
}

/// Prélèvement des prêts de « Bank And Credit » : la banque prélève tout au changement de période (règles lues dans LoanService.lua,
/// prélèvement du 10 déc. vérifié au centime). Alerte si le solde est sous le prélèvement (critique) ou sous le prélèvement + marge (avertissement).
pub fn loan_alert(snap: &Snapshot, rules: &Rules) -> Option<Alert> {
    // liste de prêts coupée (sauvegarde) : le prélèvement calculé serait trop petit
    if snap.save.as_ref().is_some_and(|save| save.cut.contains(&crate::save::Cut::Loans)) {
        return None;
    }
    let bank = crate::pages::bank::Bank::read(snap)?;
    let due = bank.next_due().total();
    if due < 1.0 {
        return None;
    }
    let money = f(snap.data("farm"), "money");
    let short = money < due;
    if !short && money >= due * (1.0 + rules.loan_margin / 100.0) {
        return None;
    }
    let gt = snap.sections.get("farm").map(|s_| &s_.game_time).unwrap_or(&Value::Null);
    let (dpp, dip) = (f(gt, "daysPerPeriod"), f(gt, "dayInPeriod"));
    let hours = if dpp > 0.0 && dip > 0.0 { ((dpp - dip) * 24.0 + (24.0 - f(gt, "hour")) - f(gt, "minute") / 60.0).max(0.0) } else { 0.0 };
    Some(Alert {
        severity: if short { Severity::Critical } else { Severity::Warn },
        kind: "loan".into(),
        id: "due".into(),
        subject: format!("{}|{}|{}", due.round() as i64, hours.round() as i64, short as u8),
        value: money.round(),
        detail: String::new(),
    })
}

/// Alertes de production, par site :
/// - une par chaîne activée mais arrêtée (matière manquante ou sortie pleine) ;
/// - une par matière d'entrée d'une chaîne activée dont le stock tombe sous `prod_in_min` % de la capacité (avant l'arrêt) ;
/// - une par sortie dont la place restante tombe sous `prod_out_free` % de la capacité.
/// `custom` = seuils personnalisés de la sauvegarde (matière > usine > réglage global, voir `productions::effective_threshold`) ; la sévérité critique est à la moitié du seuil appliqué.
/// Une usine ignorée par le joueur (`prod:<id>`) n'est jamais signalée. Une chaîne désactivée non plus. Une matière déjà couverte par l'alerte « arrêtée » ne reçoit pas de seconde alerte.
pub fn production_alerts(productions: &Value, rules: &Rules, ignored: &[String], custom: &std::collections::HashMap<String, f64>) -> Vec<Alert> {
    use crate::pages::productions::{chain_state, effective_threshold, Chain, Dir, Why};
    let level_of = |items: &[Value], fill: &str| items.iter().find(|i| s(i, "fillType") == fill).map(|i| f(i, "level"));
    let mut out = Vec::new();
    for site in list(productions) {
        let site_id = s(site, "id");
        // usine que le joueur ne veut plus suivre : « prod:<id> » dans la liste des éléments ignorés de la sauvegarde
        if ignored.iter().any(|i| i.strip_prefix("prod:") == Some(site_id)) {
            continue;
        }
        let site_name = if s(site, "name").is_empty() { s(site, "ppName") } else { s(site, "name") };
        let (inputs, outputs) = (arr(site, "inputs"), arr(site, "outputs"));
        let (mut covered_in, mut covered_out): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
        for c in arr(site, "chains") {
            let Chain::Blocked(why) = chain_state(site, c) else { continue };
            if !rules.production {
                continue;
            }
            let value = match why {
                Why::MissingInput => {
                    for i in arr(c, "inputs") {
                        if level_of(inputs, s(i, "fillType")).map(|l| l < f(i, "amountPerCycle")).unwrap_or(false) {
                            covered_in.push(s(i, "fillType"));
                        }
                    }
                    1.0
                }
                Why::OutputFull => {
                    covered_out.extend(arr(c, "outputs").iter().map(|o| s(o, "fillType")));
                    2.0
                }
                Why::Unknown => 0.0,
            };
            let chain_name = s(c, "name");
            let subject = if chain_name.is_empty() { site_name.to_string() } else { format!("{site_name} · {chain_name}") };
            out.push(Alert { severity: Severity::Warn, kind: "production".into(), id: format!("{site_id}:{}", s(c, "id")), subject, value, detail: String::new() });
        }
        // `needed` = consommée / produite par une chaîne activée (calculé par le mod)
        if rules.prod_in {
            for i in inputs {
                let (fill, cap) = (s(i, "fillType"), f(i, "capacity"));
                if !b(i, "needed") || cap <= 0.0 || covered_in.contains(&fill) {
                    continue;
                }
                let pct = f(i, "level") / cap * 100.0;
                let min = effective_threshold(custom, rules.prod_in_min, site_id, Dir::In, fill).0;
                if pct < min {
                    let sev = if pct < min / 2.0 { Severity::Critical } else { Severity::Warn };
                    out.push(Alert { severity: sev, kind: "prodin".into(), id: format!("{site_id}:{fill}"), subject: format!("{site_name} · {}", s(i, "title")), value: pct, detail: String::new() });
                }
            }
        }
        if rules.prod_out {
            for o in outputs {
                let (fill, cap) = (s(o, "fillType"), f(o, "capacity"));
                if !b(o, "needed") || cap <= 0.0 || covered_out.contains(&fill) {
                    continue;
                }
                let free = (cap - f(o, "level")).max(0.0) / cap * 100.0;
                let min = effective_threshold(custom, rules.prod_out_free, site_id, Dir::Out, fill).0;
                if free < min {
                    let sev = if free < min / 2.0 { Severity::Critical } else { Severity::Warn };
                    out.push(Alert { severity: sev, kind: "prodout".into(), id: format!("{site_id}:{fill}"), subject: format!("{site_name} · {}", s(o, "title")), value: free, detail: String::new() });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ph_target_follows_the_soil() {
        use serde_json::json;
        let rules = Rules::default();
        // sable glaiseux bien chaulé : plus signalé
        let sandy = json!({"ph": 6.0, "soilType": 1});
        assert!(!rules.ph_low(6.0, ph_target(&sandy)));
        // argile limoneuse à 6,5 : signalée alors qu'elle dépassait l'ancien seuil fixe
        assert!(rules.ph_low(6.5, ph_target(&json!({"soilType": 4}))));
        // champ mélangé : la moyenne suit la répartition, pas le seul sol dominant
        let mixed = json!({"soilType": 2, "soilCounts": [4, 5, 0, 0]});
        assert!((ph_target(&mixed).unwrap() - (4.0 * 6.0 + 5.0 * 6.5) / 9.0).abs() < 1e-9);
        assert!(!rules.ph_low(6.11, ph_target(&mixed)));
        assert!(rules.ph_low(5.75, ph_target(&mixed)));
        // sol inconnu : pas de cible, pas d'alerte
        assert_eq!(ph_target(&json!({"soilType": 0})), None);
        assert!(!rules.ph_low(4.5, None));
    }

    fn husbandries_snapshot(data: serde_json::Value) -> crate::data::Snapshot {
        let mut snap = crate::data::Snapshot::default();
        let json = serde_json::json!({"seq": 1, "gameTime": {}, "data": data});
        snap.sections.insert("husbandries".into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
        snap
    }

    /// Eau d'un enclos à cuve manuelle : sous le seuil = alerte, sous la moitié = critique ; pas d'alerte pour l'eau automatique
    /// (le mod n'exporte alors pas `water`), un bâtiment vide, une règle coupée, ni un bâtiment ignoré.
    #[test]
    fn water_alert_only_for_manual_troughs_with_animals() {
        let snap = husbandries_snapshot(serde_json::json!([
            {"id": "p1", "name": "Pâturage", "animals": 102.0, "maxAnimals": 102.0, "water": {"capacity": 15000.0, "level": 0.0}},
            {"id": "p2", "name": "Enclos moutons", "animals": 20.0, "maxAnimals": 30.0, "water": {"capacity": 6000.0, "level": 900.0}},
            {"id": "p3", "name": "Enclos plein", "animals": 5.0, "maxAnimals": 30.0, "water": {"capacity": 6000.0, "level": 5000.0}},
            {"id": "p4", "name": "Parc à veaux vide", "animals": 0.0, "maxAnimals": 20.0, "water": {"capacity": 6000.0, "level": 0.0}},
            {"id": "p5", "name": "Étable à eau automatique", "animals": 35.0, "maxAnimals": 35.0}
        ]));
        let rules = Rules::default();
        let none = Default::default();
        let water: Vec<Alert> = compute(&snap, &rules, &[], &none).into_iter().filter(|a| a.kind == "water").collect();
        assert_eq!(water.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["p1", "p2"]);
        assert_eq!(water[0].severity, Severity::Critical);
        assert_eq!(water[1].severity, Severity::Warn);
        assert_eq!(water[0].category(), "animals");
        assert_eq!(water[0].title(Lang::Fr), "Pâturage : eau basse (0 %)");
        assert_eq!(water[1].title(Lang::En), "Enclos moutons : water running low (15 %)");
        // bâtiment mis de côté (« husb:<id> ») : plus d'alerte pour lui
        let ignored = ["husb:p1".to_string()];
        assert_eq!(compute(&snap, &rules, &ignored, &none).iter().filter(|a| a.kind == "water").count(), 1);
        // règle coupée, ou seuil abaissé sous le niveau de p2 (15 %)
        let off = Rules { water: false, ..Rules::default() };
        assert_eq!(compute(&snap, &off, &[], &none).iter().filter(|a| a.kind == "water").count(), 0);
        let low = Rules { water_min: 10.0, ..Rules::default() };
        assert_eq!(compute(&snap, &low, &[], &none).iter().filter(|a| a.kind == "water").count(), 1);
    }

    #[test]
    fn rain_alert_needs_ready_fields_and_rain_soon() {
        let mk = |hourly: serde_json::Value, ready: bool| {
            let mut snap = crate::data::Snapshot::default();
            for (name, data) in [
                ("farm", serde_json::json!({"weather": {"isRaining": false, "hourly": hourly}})),
                ("fields", serde_json::json!([{"id": "39", "harvestReady": ready, "cropTitle": "Blé"}, {"id": "47", "harvestReady": ready, "cropTitle": "Orge"}])),
            ] {
                let json = serde_json::json!({"seq": 1, "gameTime": {}, "data": data});
                snap.sections.insert(name.into(), std::sync::Arc::new(crate::data::parse_section(&json.to_string(), std::time::SystemTime::now()).unwrap()));
            }
            snap
        };
        let h = |t: f64, ty: &str| serde_json::json!({"type": ty, "timeMs": t * 3_600_000.0});
        let soon = serde_json::json!([h(10.0, "SUN"), h(11.0, "SUN"), h(12.0, "RAIN")]);
        let rules = Rules::default();
        let a: Vec<_> = compute(&mk(soon.clone(), true), &rules, &[], &Default::default()).into_iter().filter(|x| x.kind == "rain").collect();
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].key().as_str(), a[0].value, a[0].subject.as_str()), ("rain:rain", 2.0, "12|39,47"));
        assert_eq!(title_for(Lang::Fr, "rain", &a[0].subject, a[0].value), "Pluie à 12 h (dans 2 h) : champs prêts à récolter 39, 47");
        assert_eq!(title_for(Lang::En, "rain", "12|39", 2.0), "Rain at 12 h (in 2 h): field ready to harvest 39");
        // aucun champ prêt : pas d'alerte
        assert!(!compute(&mk(soon.clone(), false), &rules, &[], &Default::default()).iter().any(|x| x.kind == "rain"));
        // averse trop lointaine (au-delà du seuil)
        let far = serde_json::json!([h(10.0, "SUN"), h(11.0, "SUN"), h(12.0, "SUN"), h(13.0, "SUN"), h(14.0, "SUN"), h(15.0, "SUN"), h(16.0, "SUN"), h(17.0, "SUN"), h(18.0, "SUN"), h(19.0, "SUN"), h(20.0, "RAIN")]);
        assert!(!compute(&mk(far, true), &rules, &[], &Default::default()).iter().any(|x| x.kind == "rain"));
        // il pleut déjà : pas d'alerte
        let now = serde_json::json!([h(10.0, "RAIN"), h(11.0, "SUN"), h(12.0, "RAIN")]);
        assert!(!compute(&mk(now, true), &rules, &[], &Default::default()).iter().any(|x| x.kind == "rain"));
        // règle coupée
        let mut off = Rules::default();
        off.rain = false;
        assert!(!compute(&mk(soon, true), &off, &[], &Default::default()).iter().any(|x| x.kind == "rain"));
    }

    #[test]
    fn fermented_bunker_silos_raise_one_alert_until_opened() {
        let st = |state: &str, level: f64| serde_json::json!({"silos": [
            {"id": "b1", "kind": "bunkerSilo", "name": "Silo à ensilage", "state": state, "contents": [{"fillType": "SILAGE", "title": "Ensilage", "level": level}]},
            {"id": "b2", "kind": "bunkerSilo", "name": "Autre silo", "state": "FILL", "contents": [{"fillType": "SILAGE", "title": "Ensilage", "level": 900.0}]},
            {"id": "s1", "kind": "silo", "name": "Silo", "state": "FERMENTED", "contents": [{"fillType": "WHEAT", "title": "Blé", "level": 5.0}]}
        ]});
        let a = bunker_alerts(&st("FERMENTED", 120000.0));
        assert_eq!(a.len(), 1, "seulement le silo-couloir fermenté");
        assert_eq!((a[0].kind.as_str(), a[0].key().as_str(), a[0].severity), ("bunker", "bunker:b1", Severity::Info));
        assert_eq!(a[0].title(Lang::Fr), "Silo à ensilage : fermentation terminée (Ensilage), prêt à ouvrir");
        assert_eq!(a[0].title(Lang::En), "Silo à ensilage: fermentation finished (Ensilage), ready to open");
        assert_eq!(a[0].category(), "storage");
        // ouvert (vidange) ou vide : l'alerte disparaît
        assert!(bunker_alerts(&st("DRAIN", 120000.0)).is_empty());
        assert!(bunker_alerts(&st("FERMENTED", 0.0)).is_empty());
        // règle coupée : aucune alerte dans le calcul complet
        let mut snap = Snapshot::default();
        let j = serde_json::json!({"seq": 1, "gameTime": null, "data": st("FERMENTED", 120000.0)});
        snap.sections.insert("storage".into(), std::sync::Arc::new(crate::data::parse_section(&j.to_string(), std::time::SystemTime::now()).unwrap()));
        let mut rules = Rules::default();
        assert!(rules.bunker && compute(&snap, &rules, &[], &Default::default()).iter().any(|x| x.kind == "bunker"));
        rules.bunker = false;
        assert!(!compute(&snap, &rules, &[], &Default::default()).iter().any(|x| x.kind == "bunker"));
    }

    #[test]
    fn urgency_order() {
        let al = |sev, kind: &str, id: &str, value: f64| Alert { severity: sev, kind: kind.into(), id: id.into(), subject: String::new(), value, detail: String::new() };
        let mut v = vec![
            al(Severity::Info, "harvest", "10", 0.0),
            al(Severity::Info, "harvest", "9", 0.0),
            al(Severity::Warn, "fuel", "7", 20.0),
            al(Severity::Warn, "contract", "5", 11.0),
            al(Severity::Warn, "contract", "6", 4.0),
            al(Severity::Critical, "silo", "a", 99.0),
            al(Severity::Warn, "weeds", "3", 30.0),
            al(Severity::Warn, "weeds", "4", 60.0),
            al(Severity::Warn, "fuel", "8", 10.0),
        ];
        v.sort_by(urgency_cmp);
        let order: Vec<String> = v.iter().map(|a| a.key()).collect();
        assert_eq!(order, ["silo:a", "contract:6", "contract:5", "fuel:8", "fuel:7", "weeds:4", "weeds:3", "harvest:9", "harvest:10"]);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn pasture_by_distance() {
        let h = vec![json!({"x": 100.0, "z": 100.0})];
        assert!(is_pasture(&json!({"x": 130.0, "z": 100.0}), &h));
        assert!(!is_pasture(&json!({"x": 200.0, "z": 100.0}), &h));
    }

    #[test]
    fn weeds_from_histogram_and_fallback() {
        // 20 points : 5 grandes (état 5), 15 flétries après herbicide (états 7 et 9)
        let mut h = vec![0.0; 16];
        h[5] = 5.0;
        h[7] = 10.0;
        h[9] = 5.0;
        let w = weeds(&json!({"weedStates": h, "soil": {"weed": 7.6}}));
        assert!(w.exact && (w.active - 0.25).abs() < 1e-9 && (w.treated - 0.75).abs() < 1e-9 && w.dominant == 5);
        // champ 39 de l'auteur avec l'ancien export : moyenne 7,6 -> traitées, aucune alerte
        let old = weeds(&json!({"soil": {"weed": 7.6}}));
        assert!(!old.exact && old.active == 0.0 && old.treated == 1.0);
        // l'ancien export avec 5,0 (tous les points en grandes herbes) reste une alerte
        assert_eq!(weeds(&json!({"soil": {"weed": 5.0}})).active, 1.0);
        assert_eq!(weeds(&json!({"soil": {"weed": 0.4}})).active, 0.0);
    }

    #[test]
    fn days_left_alert_uses_game_consumption() {
        // porcherie (export réel du 19 déc.) : 23 420 L de nourriture à 4 675 L/jour = 5 jours, 27 % du silo (sous le seuil de 30 %)
        let snap = husbandries_snapshot(json!([
            {"id": "p", "name": "Porcherie", "animals": 220.0, "maxAnimals": 286.0, "foodCapacity": 40000.0, "foodTotal": 30000.0, "foodPerDay": 4675.0},
            {"id": "q", "name": "Étable", "animals": 20.0, "maxAnimals": 20.0, "foodCapacity": 10000.0, "foodTotal": 4000.0, "foodPerDay": 6000.0},
            {"id": "r", "name": "Presque vide", "animals": 20.0, "maxAnimals": 20.0, "foodCapacity": 10000.0, "foodTotal": 1000.0, "foodPerDay": 6000.0},
            {"id": "v", "name": "Pâturage", "animals": 102.0, "maxAnimals": 102.0, "foodCapacity": 75000.0, "foodTotal": 70000.0, "foodPerDay": 1000.0,
             "water": {"capacity": 15000.0, "level": 4642.0}, "waterPerDay": 11000.0},
            {"id": "w", "name": "Sans débit exporté", "animals": 5.0, "maxAnimals": 5.0, "foodCapacity": 1000.0, "foodTotal": 500.0}]));
        let none = Default::default();
        let al = |r: &Rules| compute(&snap, r, &[], &none);
        let days: Vec<Alert> = al(&Rules::default()).into_iter().filter(|a| a.kind.ends_with("days")).collect();
        let mut keys: Vec<String> = days.iter().map(|a| a.key()).collect();
        keys.sort();
        // p : 6,4 j, pas d'alerte ; q : 0,67 j -> alerte ; r : 10 % déjà alerté en pourcentage, pas de doublon ; v : eau 0,42 j -> alerte
        assert_eq!(keys, vec!["fooddays:q", "waterdays:v"]);
        let q = days.iter().find(|a| a.id == "q").unwrap();
        assert_eq!(q.severity, Severity::Warn);
        assert_eq!(q.title(Lang::Fr), "Étable : nourriture pour ≈ 16 h");
        assert_eq!(days.iter().find(|a| a.id == "v").unwrap().title(Lang::En), "Pâturage : water left for ≈ 10 h");
        assert!(al(&Rules::default()).iter().any(|a| a.key() == "food:r"));
        // seuil à 7 jours : la porcherie p y passe aussi ; règle coupée : plus aucune alerte de durée
        assert!(al(&Rules { days_min: 7.0, ..Rules::default() }).iter().any(|a| a.key() == "fooddays:p"));
        assert!(!al(&Rules { days_left: false, ..Rules::default() }).iter().any(|a| a.kind.ends_with("days")));
        // le niveau critique commence à la moitié du seuil : 0,67 j est sous 1 j mais pas sous 0,5 j
        assert_eq!(al(&Rules { days_min: 1.5, ..Rules::default() }).iter().find(|a| a.key() == "fooddays:q").unwrap().severity, Severity::Critical);
    }

    #[test]
    fn weeds_alert_follows_minimum_stage_and_share() {
        // champ 78 (export réel du 19 déc.) : 9 points traités, 3 points de grandes herbes, 12 en tout
        let f = json!({"crop": "SUNFLOWER", "plantsWeed": true, "weedStates": [0,0,0,0,0,3,0,0,9,0,0,0,0,0,0,0]});
        let w = weeds(&f);
        assert!((w.active - 0.25).abs() < 1e-9 && (w.treated - 0.75).abs() < 1e-9);
        let mut r = Rules::default(); // 20 %, stade 3
        assert!(r.weeds_hit(&w));
        r.weeds_pct = 30.0; // seuil relevé : plus d'alerte
        assert!(!r.weeds_hit(&w));
        r.weeds_pct = 20.0;
        r.weeds_min_stage = 6; // seulement les herbes affaiblies : les grandes ne comptent plus
        assert_eq!(r.weeds_share(&w), 0.0);
        assert!(!r.weeds_hit(&w));
        r.weeds_min_stage = 5;
        assert!(r.weeds_hit(&w));
        // ancien export : tout ou rien selon le stade dominant
        let old = weeds(&json!({"soil": {"weed": 4.0}}));
        assert_eq!(old.active_from(4), 1.0);
        assert_eq!(old.active_from(5), 0.0);
    }

    #[test]
    fn weeds_on_harvested_or_empty_fields_are_optional() {
        use serde_json::json;
        let h = [0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let wheat = |id: &str, gs: u32, extra: Value| {
            let mut v = json!({"id": id, "crop": "WHEAT", "growthState": gs, "maxHarvestState": 8, "weedStates": h, "x": 900.0, "z": 900.0});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        // 1 en culture, 2 coupé, 3 chaumes broyés (`cut` faux, état au-dessus du maximum), 4 vide, 5 flétri
        let fields = json!([wheat("1", 3, json!({})), wheat("2", 11, json!({"cut": true})), wheat("3", 10, json!({"cut": false})),
            {"id": "4", "weedStates": h, "x": 900.0, "z": 900.0}, wheat("5", 9, json!({"withered": true}))]);
        let mut snap = crate::data::Snapshot::default();
        let section = json!({"seq": 1, "gameTime": {}, "data": fields});
        snap.sections.insert("fields".into(), std::sync::Arc::new(crate::data::parse_section(&section.to_string(), std::time::SystemTime::now()).unwrap()));
        let ids = |r: &Rules| -> Vec<String> { compute(&snap, r, &[], &Default::default()).into_iter().filter(|a| a.kind == "weeds").map(|a| a.id).collect() };
        let mut rules = Rules::default();
        assert!(!rules.weeds_idle);
        assert_eq!(ids(&rules), ["1", "5"]);
        rules.weeds_idle = true;
        assert_eq!(ids(&rules), ["1", "2", "3", "4", "5"]);
    }

    #[test]
    fn crops_that_plant_no_weeds_are_ignored() {
        // champ 15 de l'auteur : herbe de prairie, 3 points sur 8 à l'état 6
        let mut h = vec![0.0; 16];
        h[0] = 5.0;
        h[6] = 3.0;
        let grass = json!({"crop": "FIELDGRASS", "plantsWeed": false, "weedStates": h.clone(), "soil": {"weed": 2.25}});
        assert_eq!(weeds(&grass).active, 0.0);
        assert!(!weeds_apply(&grass));
        // ancien export sans `plantsWeed` : FIELDGRASS reconnu quand même
        assert_eq!(weeds(&json!({"crop": "FIELDGRASS", "weedStates": h.clone()})).active, 0.0);
        // une culture qui plante des mauvaises herbes reste comptée
        let wheat = json!({"crop": "WHEAT", "plantsWeed": true, "weedStates": h});
        assert!((weeds(&wheat).active - 0.375).abs() < 1e-9);
    }

    #[test]
    fn titles_in_both_languages() {
        assert_eq!(title_for(Lang::Fr, "weeds", "39", 62.0), "Champ 39 : mauvaises herbes (62 %)");
        assert_eq!(title_for(Lang::Fr, "ph", "115", 6.03), "Champ 115 : pH bas (6,03)");
        assert_eq!(title_for(Lang::En, "ph", "115", 6.03), "Field 115 : low pH (6.03)");
        assert_eq!(category_of("straw"), "animals");
        assert_eq!(category_of("water"), "animals");
        assert_eq!(category_of("production"), "productions");
        assert_eq!(title_for(Lang::Fr, "production", "Usine de biogaz · Fumier", 1.0), "Usine de biogaz · Fumier : arrêtée, entrée manquante");
        assert_eq!(title_for(Lang::En, "production", "Mill · Flour", 2.0), "Mill · Flour : stopped, output full");
    }

    /// Données réelles (ALMANACH_TEST_DATA) : on affiche ce que l'app signalerait ; avec le BGA de l'auteur (export 0.7.0, sans `enabled`)
    /// les chaînes fumier / lisier / betteraves vides doivent sortir, la luzerne désactivée non.
    #[test]
    fn real_production_alerts_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join("productions.json")) else { return };
        let v: Value = serde_json::from_str(&text).unwrap();
        let al = production_alerts(&v["data"], &Rules::default(), &[], &Default::default());
        for a in &al {
            println!("{} | {} | {}", a.key(), a.title(Lang::Fr), a.severity as i32);
        }
        if let Some(bga) = list(&v["data"]).iter().find(|p| s(p, "id") == "BGA") {
            let ids: Vec<&str> = al.iter().filter(|a| a.id.starts_with("BGA:")).map(|a| a.id.as_str()).collect();
            assert!(!ids.contains(&"BGA:biogasalfalfa") && !ids.contains(&"BGA:biogas"), "{ids:?} {}", bga["name"]);
        }
    }

    /// Données réelles : un bâtiment avec animaux dont la cuve d'eau manuelle est sous le seuil doit sortir ; l'eau automatique jamais.
    #[test]
    fn real_water_alerts_if_available() {
        let Some(dir) = std::env::var_os("ALMANACH_TEST_DATA") else { return };
        let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join("husbandries.json")) else { return };
        let v: Value = serde_json::from_str(&text).unwrap();
        let snap = husbandries_snapshot(v["data"].clone());
        let al: Vec<Alert> = compute(&snap, &Rules::default(), &[], &Default::default()).into_iter().filter(|a| a.kind == "water").collect();
        for a in &al {
            println!("{} | {} | {}", a.key(), a.title(Lang::Fr), a.severity as i32);
        }
        for h in list(&v["data"]) {
            let low_trough = f(h, "animals") > 0.0 && h.get("water").map(|w| f(w, "capacity") > 0.0 && f(w, "level") / f(w, "capacity") * 100.0 < Rules::default().water_min).unwrap_or(false);
            assert_eq!(al.iter().any(|a| a.id == s(h, "id")), low_trough, "{}", s(h, "name"));
        }
    }

    #[test]
    fn production_stock_thresholds_before_the_stop() {
        // BGA : ensilage à 12 % (sous 15 %), fumier à 60 % (bon), digestat presque plein (4 % de place), luzerne désactivée à 0 % (ignorée),
        // lisier vide mais déjà couvert par l'alerte « arrêtée »
        let site = json!({"id": "BGA", "name": "Usine", "chains": [
            {"id": "silage", "name": "Ensilage", "status": "running", "enabled": true, "active": true, "inputs": [{"fillType": "SILAGE", "amountPerCycle": 2120.0}], "outputs": [{"fillType": "DIGESTATE", "amountPerCycle": 1910.0}]},
            {"id": "manure", "name": "Fumier", "status": "running", "enabled": true, "active": true, "inputs": [{"fillType": "MANURE", "amountPerCycle": 505.0}], "outputs": []},
            {"id": "liquid", "name": "Lisier", "status": "missing_inputs", "enabled": true, "active": false, "inputs": [{"fillType": "LIQUIDMANURE", "amountPerCycle": 505.0}], "outputs": []}
        ], "inputs": [
            {"fillType": "SILAGE", "title": "Ensilage", "level": 18000.0, "capacity": 150000.0, "needed": true},
            {"fillType": "MANURE", "title": "Fumier", "level": 14400.0, "capacity": 24000.0, "needed": true},
            {"fillType": "LIQUIDMANURE", "title": "Lisier", "level": 0.0, "capacity": 24000.0, "needed": true},
            {"fillType": "ALFALFA_FERMENTED", "title": "Luzerne", "level": 0.0, "capacity": 150000.0, "needed": false}
        ], "outputs": [{"fillType": "DIGESTATE", "title": "Digestat", "level": 720000.0, "capacity": 750000.0, "needed": true}]});
        let al = production_alerts(&json!([site.clone()]), &Rules::default(), &[], &Default::default());
        let keys: Vec<String> = al.iter().map(|a| a.key()).collect();
        assert_eq!(keys, vec!["production:BGA:liquid", "prodin:BGA:SILAGE", "prodout:BGA:DIGESTATE"]);
        assert!((al[1].value - 12.0).abs() < 1e-9 && (al[2].value - 4.0).abs() < 1e-9);
        assert_eq!(al[1].severity, Severity::Warn);
        assert_eq!(al[1].title(Lang::Fr), "Usine · Ensilage : stock d'entrée bas (12 %)");
        assert_eq!(al[2].title(Lang::En), "Usine · Digestat : output almost full, room left (4 %)");
        // seuils réglés plus bas / règles coupées
        let mut r = Rules::default();
        r.prod_in_min = 10.0;
        r.prod_out = false;
        let keys: Vec<String> = production_alerts(&json!([site.clone()]), &r, &[], &Default::default()).iter().map(|a| a.key()).collect();
        assert_eq!(keys, vec!["production:BGA:liquid"]);
        // règle « arrêtée » coupée : le lisier vide reçoit alors l'alerte de stock bas (critique : sous la moitié du seuil)
        r.production = false;
        r.prod_in_min = 15.0;
        let al = production_alerts(&json!([site]), &r, &[], &Default::default());
        assert!(al.iter().any(|a| a.key() == "prodin:BGA:LIQUIDMANURE" && a.severity == Severity::Critical));
    }

    /// Seuils personnalisés d'usine : la matière l'emporte sur l'usine, l'usine sur le réglage global ; une autre usine n'est pas touchée.
    #[test]
    fn custom_production_thresholds_override_global_per_item_then_site() {
        use crate::pages::productions::{threshold_key, Dir};
        let site = json!({"id": "BGA", "name": "Usine", "chains": [
            {"id": "silage", "name": "Ensilage", "status": "running", "enabled": true, "active": true, "inputs": [{"fillType": "SILAGE", "amountPerCycle": 2120.0}], "outputs": [{"fillType": "DIGESTATE", "amountPerCycle": 1910.0}]}
        ], "inputs": [{"fillType": "SILAGE", "title": "Ensilage", "level": 18000.0, "capacity": 150000.0, "needed": true}],
           "outputs": [{"fillType": "DIGESTATE", "title": "Digestat", "level": 720000.0, "capacity": 750000.0, "needed": true}]});
        let sites = json!([site]);
        let r = Rules::default();
        let run = |c: &[(String, f64)]| -> Vec<(String, Severity)> {
            let m: std::collections::HashMap<String, f64> = c.iter().cloned().collect();
            production_alerts(&sites, &r, &[], &m).iter().map(|a| (a.key(), a.severity)).collect()
        };
        let (in_site, out_site) = (threshold_key("BGA", Dir::In, None), threshold_key("BGA", Dir::Out, None));
        let (in_item, out_item) = (threshold_key("BGA", Dir::In, Some("SILAGE")), threshold_key("BGA", Dir::Out, Some("DIGESTATE")));
        assert_eq!((in_site.as_str(), in_item.as_str(), out_item.as_str()), ("site:BGA:in", "in:BGA:SILAGE", "out:BGA:DIGESTATE"));
        // référence : stock 12 % (< 15 %, pas sous 7,5 %) et place restante 4 % (< 10 %, et sous 5 %) -> deux alertes, la sortie est critique
        assert_eq!(run(&[]), vec![("prodin:BGA:SILAGE".to_string(), Severity::Warn), ("prodout:BGA:DIGESTATE".to_string(), Severity::Critical)]);
        // seuil d'usine plus bas : 12 % n'est plus sous 8 %, mais la sortie (autre sens) est inchangée
        assert_eq!(run(&[(in_site.clone(), 8.0)]).iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), vec!["prodout:BGA:DIGESTATE"]);
        // seuil d'usine sur les sorties : 4 % n'est plus sous 3 %
        assert_eq!(run(&[(out_site.clone(), 3.0)]).iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), vec!["prodin:BGA:SILAGE"]);
        // la matière l'emporte sur l'usine, dans les deux sens (usine à 8 %, matière à 20 % -> alerte ; usine à 30 %, matière à 5 % -> pas d'alerte)
        assert!(run(&[(in_site.clone(), 8.0), (in_item.clone(), 20.0)]).iter().any(|a| a.0 == "prodin:BGA:SILAGE"));
        assert!(!run(&[(in_site.clone(), 30.0), (in_item.clone(), 5.0)]).iter().any(|a| a.0 == "prodin:BGA:SILAGE"));
        // la gravité suit le seuil appliqué : 12 % est sous la moitié de 30 %, pas sous la moitié de 15 %
        assert_eq!(run(&[(in_item, 30.0)])[0], ("prodin:BGA:SILAGE".to_string(), Severity::Critical));
        // et dans l'autre sens : un seuil de sortie à 7 % ramène 4 % de critique à simple alerte (4 > 3,5)
        assert_eq!(run(&[(out_item, 7.0)]).last().unwrap(), &("prodout:BGA:DIGESTATE".to_string(), Severity::Warn));
        // le seuil d'une autre usine ne change rien ici
        assert_eq!(run(&[(threshold_key("AUTRE", Dir::In, None), 1.0)]), run(&[]));
    }

    /// Prêts de Bank And Credit de l'auteur après le prélèvement du 10 déc. : prochain prélèvement 36 308 €.
    #[test]
    fn loan_alert_follows_balance_and_margin() {
        use crate::data::Section;
        use std::sync::Arc;
        let mk = |data: Value, gt: Value| Arc::new(Section { seq: 1, wall: String::new(), modified: std::time::SystemTime::now(), game_time: gt, data, session: String::new(), mod_version: String::new(), role: String::new() });
        let build = |money: f64| {
            let mut snap = Snapshot::default();
            snap.sections.insert("rules".into(), mk(json!({"bank": {"present": true}}), Value::Null));
            snap.sections.insert("farm".into(), mk(json!({"money": money}), json!({"daysPerPeriod": 2.0, "dayInPeriod": 1.0, "hour": 10.0, "minute": 30.0})));
            snap.sections.insert("bank".into(), mk(json!({"loans": [
                {"id": 4, "type": 1, "amount": 1300000.0, "restAmount": 617202.07, "interestRate": 4.0, "riskLevel": 1, "duration": 60, "restDuration": 27, "paidOff": false, "monthlyPayment": 23941.48},
                {"id": 5, "type": 1, "amount": 684000.0, "restAmount": 545071.74, "interestRate": 3.25, "riskLevel": 1, "duration": 60, "restDuration": 47, "paidOff": false, "monthlyPayment": 12366.72}]}), Value::Null));
            snap
        };
        let r = Rules::default();
        // confortable : 99 677 € pour 36 308 € (marge 20 % = 43 570 €)
        assert!(loan_alert(&build(99677.0), &r).is_none());
        // juste : sous le prélèvement + 20 %
        let a = loan_alert(&build(40000.0), &r).unwrap();
        assert_eq!(a.severity, Severity::Warn);
        assert_eq!(a.key(), "loan:due");
        // insuffisant : sous le prélèvement
        let a = loan_alert(&build(20000.0), &r).unwrap();
        assert_eq!(a.severity, Severity::Critical);
        // 1 jour restant dans une période de 2 jours à 10 h 30 : 24 + 13,5 h = 38 h
        assert_eq!(a.subject, "36308|38|1");
        assert_eq!(a.title(Lang::Fr), "Prêts : 36 308 € à payer dans 2 j, solde insuffisant (20 000 €)");
        assert_eq!(a.title(Lang::En), "Loans: 36,308 € due in 2 d, balance too low (20,000 €)");
        // marge à 0 : seulement sous le prélèvement ; règle de prêt sans le mod = aucune alerte
        let mut r0 = Rules::default();
        r0.loan_margin = 0.0;
        assert!(loan_alert(&build(40000.0), &r0).is_none());
        assert!(loan_alert(&Snapshot::default(), &r).is_none());
        assert_eq!(category_of("loan"), "finances");
    }

    #[test]
    fn an_ignored_factory_raises_nothing() {
        // jus de raisin de l'auteur : tonneaux à 5 % mais consommation très lente, usine marquée « ne plus surveiller »
        let sites = json!([
            {"id": "raisinEtape2", "name": "Jus", "chains": [{"id": "a", "name": "Jus", "status": "running", "enabled": true, "active": true, "inputs": [{"fillType": "BARREL", "amountPerCycle": 1.0}], "outputs": []}],
             "inputs": [{"fillType": "BARREL", "title": "Tonneau", "level": 50.0, "capacity": 1000.0, "needed": true}], "outputs": []},
            {"id": "Boulangerie", "name": "Boulangerie", "chains": [], "inputs": [{"fillType": "FLOUR", "title": "Farine", "level": 10.0, "capacity": 1000.0, "needed": true}], "outputs": []}
        ]);
        let all = production_alerts(&sites, &Rules::default(), &[], &Default::default());
        assert_eq!(all.iter().map(|a| a.key()).collect::<Vec<_>>(), vec!["prodin:raisinEtape2:BARREL", "prodin:Boulangerie:FLOUR"]);
        let kept = production_alerts(&sites, &Rules::default(), &["prod:raisinEtape2".to_string(), "136".to_string()], &Default::default());
        assert_eq!(kept.iter().map(|a| a.key()).collect::<Vec<_>>(), vec!["prodin:Boulangerie:FLOUR"]);
        // « husb:… » ou un numéro de champ ne masquent pas une usine du même nom
        assert_eq!(production_alerts(&sites, &Rules::default(), &["husb:Boulangerie".to_string(), "Boulangerie".to_string()], &Default::default()).len(), 2);
    }

    #[test]
    fn enabled_but_stopped_chains_raise_an_alert() {
        // site de l'auteur (BGA) le 10 déc. : ensilage en marche, fumier / lisier / betteraves activés mais vides, luzerne désactivée
        let site = json!({"id": "BGA", "name": "Usine de biogaz", "chains": [
            {"id": "biogas", "name": "Ensilage", "status": "running", "enabled": true, "active": true, "inputs": [], "outputs": []},
            {"id": "biogasManure", "name": "Fumier", "status": "missing_inputs", "enabled": true, "active": false, "inputs": [], "outputs": []},
            {"id": "biogasLiquidManure", "name": "Lisier", "status": "missing_inputs", "enabled": true, "active": false, "inputs": [], "outputs": []},
            {"id": "biogasalfalfa", "name": "Luzerne", "status": "inactive", "enabled": false, "active": false, "inputs": [], "outputs": []},
            {"id": "x", "name": "Plein", "status": "no_output_space", "enabled": true, "active": false, "inputs": [], "outputs": []}
        ]});
        let al = production_alerts(&json!([site]), &Rules::default(), &[], &Default::default());
        assert_eq!(al.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["BGA:biogasManure", "BGA:biogasLiquidManure", "BGA:x"]);
        assert_eq!(al[0].subject, "Usine de biogaz · Fumier");
        assert_eq!(al.iter().map(|a| a.value).collect::<Vec<_>>(), vec![1.0, 1.0, 2.0]);
        assert!(al.iter().all(|a| a.severity == Severity::Warn && a.category() == "productions"));
        assert!(production_alerts(&json!([]), &Rules::default(), &[], &Default::default()).is_empty());
    }

    #[test]
    fn two_storages_of_one_building_are_merged() {
        let st = serde_json::json!({"silos": [
            {"id": "p1", "kind": "silo", "name": "Racines", "capacity": 50000.0, "contents": [{"fillType": "SUGARBEET", "level": 50000.0, "capacity": 50000.0}]},
            {"id": "p1", "kind": "silo", "name": "Racines", "capacity": 500000.0, "contents": [{"fillType": "SUGARBEET", "level": 128476.0, "capacity": 500000.0}]},
            {"id": "p2", "kind": "silo", "name": "Autre", "capacity": 1000.0, "contents": []}
        ]});
        let m = merged_silos(&st);
        assert_eq!(m.len(), 2);
        assert_eq!(f(&m[0], "capacity"), 550000.0);
        assert_eq!(f(&m[0]["contents"][0], "level"), 178476.0);
        assert_eq!(f(&m[0]["contents"][0], "capacity"), 550000.0);
        assert!((silo_pct(&m[0]).unwrap() - 32.45).abs() < 0.01);
        // ancien export (sans capacité par produit, 100 000 + 100 000) : jamais au-dessus de 100 %
        let old = serde_json::json!({"silos": [
            {"id": "p1", "kind": "silo", "name": "R", "capacity": 100000.0, "contents": [{"fillType": "SUGARBEET", "level": 50000.0}]},
            {"id": "p1", "kind": "silo", "name": "R", "capacity": 100000.0, "contents": [{"fillType": "SUGARBEET", "level": 128476.0}]}
        ]});
        let m = merged_silos(&old);
        assert!(silo_pct(&m[0]).unwrap() < 100.0);
    }
}

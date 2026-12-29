//! Section `vehicles` d'après `vehicles.xml` d'une sauvegarde et les fiches du catalogue, sous la forme de l'export du mod.
//! Ce que ni la sauvegarde ni la fiche ne donnent est absent. En plus de l'export, pour un véhicule dont la fiche manque :
//! `sheet` (la raison, `catalog::Missing::code`), `file` (nom du fichier de la fiche) et `source` (titre du mod ou du DLC).
//!
//! Advanced Damage System met les dégâts du jeu à 0 et garde son propre état : `damage`, `repairCost` et `sellValue` ne sont pas
//! donnés pour les machines qu'il gère. Une panne pas encore découverte est dans la sauvegarde et fausse la valeur de revente : la
//! masquer seulement sur les machines concernées trahirait la panne, donc aucune machine gérée par ADS n'a de valeur.
use crate::catalog::{Catalog, Sheet};
use crate::save::{attr, child, children, clean, document, put, usable_id, Cut, Cuts};
use roxmltree::Node;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Carburants, à part des autres chargements (les mêmes que dans le mod).
const FUELS: [&str; 4] = ["DIESEL", "ELECTRICCHARGE", "METHANE", "DEF"];

/// Véhicules d'une ferme (plusieurs centaines dans une grande partie), puis outils attelés, réservoirs et options de chacun.
pub const MAX_VEHICLES: usize = 5000;
const MAX_ATTACHED: usize = 32;
const MAX_TANKS: usize = 64;
const MAX_OPTIONS: usize = 256;

fn round(v: f64, dec: i32) -> f64 {
    let k = 10f64.powi(dec);
    (v * k).round() / k
}

/// `amount` moyen et premier `amount` des nœuds (peinture : la moyenne ; saleté : la carrosserie, en premier).
fn amounts(node: Node, name: &'static str) -> Option<(f64, f64)> {
    let all: Vec<f64> = children(node, name).filter_map(|n| attr(n, "amount")).collect();
    let mean = all.iter().sum::<f64>() / all.len().max(1) as f64;
    all.first().map(|first| (mean, *first))
}

/// État tenu par Advanced Damage System. `None` : machine qu'il ne gère pas, ou que le joueur en a exclue.
/// `known_format` : la version du mod écrit les pannes comme on sait les lire (0.9.x).
fn ads(v: Node, known_format: bool) -> Option<Value> {
    let node = child(v, "AdvancedDamageSystem").filter(|a| a.attribute("isExcludedByPlayer") != Some("true"))?;
    let mut out = Map::from_iter([("excluded".to_string(), false.into())]);
    put(&mut out, "condition", attr(node, "condition").filter(|c| (0.0..=1.0).contains(c)).map(|c| round(c * 100.0, 1)));
    put(&mut out, "status", node.attribute("state").and_then(|s| s.strip_prefix("ads_spec_state_")).map(clean));
    // seulement les pannes découvertes. Une liste qu'on ne sait pas lire n'est pas annoncée vide.
    if known_format {
        put(&mut out, "breakdowns", node.attribute("breakdowns").and_then(breakdowns));
    }
    Some(Value::Object(out))
}

/// Pannes découvertes : « id,étape,minuteur,visible,… » séparées par des points-virgules.
fn breakdowns(text: &str) -> Option<Vec<Value>> {
    let mut found = Vec::new();
    for record in text.split(';').filter(|r| !r.trim().is_empty()) {
        let fields: Vec<&str> = record.split(',').map(str::trim).collect();
        let [id, stage, _, visible, ..] = fields[..] else { return None };
        match visible {
            "1" | "true" => found.push(json!({"id": clean(id), "stage": stage.parse::<f64>().ok()?})),
            "0" | "false" => {}
            _ => return None,
        }
    }
    found.sort_by_key(|b| b["id"].as_str().unwrap_or("").to_string());
    Some(found)
}

/// Valeur de revente du jeu (machine non gérée par ADS). Formule vérifiée contre l'export du mod.
fn sell_value(sheet: &Sheet, price: f64, age_months: f64, hours: f64, damage: f64, wear: f64) -> f64 {
    let used = 1.0 - hours.powf(if sheet.has_power { 1.0 } else { 1.3 }) / sheet.lifetime;
    let years = age_months.floor() / 12.0;
    let aged = if years > 0.0 { (0.75 - 0.1 * years.ln()).min(0.85) } else { 0.85 };
    (price * used * aged - repair_cost(price, damage) - repaint_cost(price, wear)).max(price * 0.03)
}

fn repair_cost(price: f64, damage: f64) -> f64 {
    price * damage.powf(1.5) * 0.09
}

fn repaint_cost(price: f64, wear: f64) -> f64 {
    price * (wear / 100.0).sqrt() * 2.0
}

/// Réservoirs : (carburants, chargements). Les réservoirs d'air et ceux qui sont vides et sans produit ne disent rien.
fn tanks(v: Node, sheet: Option<&Sheet>, config: Option<&str>, cut: &mut Cuts) -> (Vec<Value>, Vec<Value>) {
    let (mut fuels, mut loads) = (Vec::new(), Vec::new());
    // film, ficelle, filet : la place dépend du consommable et de ses emplacements, pas du réservoir de la fiche
    let consumables: Vec<&str> = child(v, "consumable").into_iter().flat_map(|c| children(c, "type")).filter_map(|t| t.attribute("typeName")).take(MAX_TANKS).collect();
    for (n, u) in child(v, "fillUnit").into_iter().flat_map(|f| children(f, "unit")).enumerate() {
        if n == MAX_TANKS {
            cut.insert(Cut::Details);
            break;
        }
        let (Some(index), Some(product), Some(level)) = (attr(u, "index"), u.attribute("fillType"), attr(u, "fillLevel")) else { continue };
        let fuel = FUELS.contains(&product);
        if product == "AIR" || product == "UNKNOWN" || (!fuel && level <= 0.0) {
            continue;
        }
        let capacity = sheet.filter(|_| !consumables.contains(&product)).and_then(|s| s.capacity(config, index as usize)).map(|c| round(c, 1));
        let mut tank = Map::from_iter([("level".to_string(), round(level, 1).into())]);
        put(&mut tank, "capacity", capacity);
        tank.insert(if fuel { "type" } else { "fillType" }.into(), clean(product).into());
        if !fuel {
            tank.insert("unit".into(), (index as i64).into());
        }
        if fuel { &mut fuels } else { &mut loads }.push(Value::Object(tank));
    }
    // la ration d'une mélangeuse est enregistrée à part, produit par produit
    let mixed: f64 = child(v, "mixerWagon").into_iter().flat_map(|m| children(m, "fillType")).filter_map(|f| attr(f, "fillLevel")).sum();
    if mixed > 0.0 {
        loads.push(json!({"fillType": "FORAGE", "level": round(mixed, 1)}));
    }
    (fuels, loads)
}

/// Identifiants des outils attelés à ce véhicule.
fn attached<'a, 'i: 'a>(v: Node<'a, 'i>) -> impl Iterator<Item = &'a str> {
    child(v, "attacherJoints").into_iter().flat_map(|a| children(a, "attachedImplement")).filter_map(|i| i.attribute("attachedVehicleUniqueId"))
}

fn vehicle(v: Node, titles: &HashMap<String, String>, roots: &HashMap<&str, &str>, ads_format: bool, catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    let id = v.attribute("uniqueId")?;
    let file = v.attribute("filename")?;
    let mut out = Map::from_iter([("id".to_string(), id.into())]);

    let active: Vec<(&str, &str)> = children(v, "configuration").filter(|c| c.attribute("isActive") == Some("true")).filter_map(|c| c.attribute("name").zip(c.attribute("id"))).take(MAX_OPTIONS).collect();
    let chosen = |config: &str| active.iter().find(|(name, _)| *name == config).map(|(_, id)| *id);
    let sheet = catalog.sheet(file);
    match &sheet {
        Ok(s) => {
            let items: Vec<_> = active.iter().filter_map(|(config, id)| s.item(config, id)).collect();
            let picked = |get: fn(&crate::catalog::Item) -> &String| items.iter().map(|i| get(i)).rfind(|t| !t.is_empty());
            let name = picked(|i| &i.vehicle_name).or_else(|| chosen("motor").and_then(|id| s.item("motor", id)).map(|i| &i.name)).filter(|n| !n.is_empty()).unwrap_or(&s.name);
            let brand = picked(|i| &i.vehicle_brand).unwrap_or(&s.brand);
            out.insert("name".into(), name.as_str().into());
            out.insert("fullName".into(), format!("{brand} {name}").trim().into());
            out.insert("storeName".into(), s.name.as_str().into());
            out.insert("brand".into(), brand.as_str().into());
            out.insert("category".into(), s.category.as_str().into());
            out.insert("motorized".into(), s.motorized.into());
            put(&mut out, "newPrice", s.price);
            if s.motorized {
                let m = s.motor(chosen("motor")).unwrap_or_default();
                let mut motor = Map::new();
                put(&mut motor, "maxRpm", m.max_rpm);
                put(&mut motor, "powerKw", m.power_kw.map(|p| round(p, 1)));
                put(&mut motor, "torqueNm", m.torque_nm.map(|t| round(t, 0)));
                out.insert("motor".into(), motor.into());
            }
        }
        Err(why) => {
            out.insert("sheet".into(), why.code().into());
            let stem = file.rsplit(['/', '\\']).next().unwrap_or(file);
            out.insert("file".into(), clean(stem.strip_suffix(".xml").unwrap_or(stem)).into());
            let name = v.attribute("modName").map(str::to_string).or_else(|| Some(file.strip_prefix("$moddir$")?.split_once('/')?.0.to_string()));
            put(&mut out, "source", name.map(|n| titles.get(&n.to_lowercase()).cloned().unwrap_or_else(|| clean(&n))));
            // une cabine ou un poste de conduite : la machine a un moteur, même sans fiche
            put(&mut out, "motorized", child(v, "enterable").or(child(v, "drivable")).map(|_| true));
        }
    }
    let sheet = sheet.ok();

    let position: Vec<f64> = children(v, "component").next().and_then(|c| c.attribute("position")).unwrap_or("").split_whitespace().filter_map(crate::save::number).collect();
    if let [x, y, z] = position[..] {
        for (key, at) in [("x", x), ("y", y), ("z", z)] {
            out.insert(key.into(), round(at, 1).into());
        }
    }

    let (fuels, loads) = tanks(v, sheet.as_deref(), chosen("fillUnit"), cut);
    out.insert("fuels".into(), fuels.into());
    out.insert("loads".into(), loads.into());

    let state = v.attribute("propertyState").unwrap_or("");
    out.insert("leased".into(), (state == "LEASED").into());
    out.insert("missionVehicle".into(), (state == "MISSION").into());
    let tools: Vec<&str> = attached(v).take(MAX_ATTACHED + 1).collect();
    let kept: Vec<&str> = tools.iter().copied().take(MAX_ATTACHED).filter(|id| usable_id(id)).collect();
    if kept.len() < tools.len() {
        cut.insert(Cut::Details);
    }
    out.insert("attached".into(), kept.into());
    put(&mut out, "rootId", root_of(id, roots));

    let worn = child(v, "wearable");
    let damage = worn.and_then(|w| attr(w, "damage")).map(|d| d.clamp(0.0, 1.0));
    let wear = worn.and_then(|w| amounts(w, "wearNode")).map(|(mean, _)| mean.clamp(0.0, 1.0));
    put(&mut out, "wear", wear.map(|w| round(w * 100.0, 1)));
    put(&mut out, "dirt", child(v, "washable").and_then(|w| amounts(w, "dirtNode")).map(|(_, body)| round(body * 100.0, 1)));

    let hours = attr(v, "operatingTime").filter(|s| *s >= 0.0).map(|s| s / 3600.0); // en secondes dans la sauvegarde
    let (age, price) = (attr(v, "age"), attr(v, "price"));
    put(&mut out, "hours", hours.map(|h| round(h, 2)));
    put(&mut out, "age", age.map(f64::floor));
    put(&mut out, "price", price.map(|p| round(p, 0)));

    if let Some(state) = ads(v, ads_format) {
        out.insert("ads".into(), state);
        return Some(Value::Object(out));
    }
    put(&mut out, "damage", damage.map(|d| round(d * 100.0, 1)));
    put(&mut out, "repairCost", damage.zip(price).map(|(d, p)| round(repair_cost(p, d), 0)));
    if let (Some(s), Some(price), Some(age), Some(hours), Some(damage), Some(wear)) = (&sheet, price, age, hours, damage, wear) {
        out.insert("sellValue".into(), round(sell_value(s, price, age, hours, damage, wear), 0).into());
    }
    Some(Value::Object(out))
}

/// Le véhicule en tête de l'attelage, `None` si c'est lui-même. Une boucle (fichier abîmé) s'arrête.
fn root_of<'a>(id: &str, parents: &HashMap<&str, &'a str>) -> Option<&'a str> {
    let mut top = None;
    for _ in 0..32 {
        match parents.get(top.unwrap_or(id)) {
            Some(parent) if *parent != id => top = Some(*parent),
            _ => return top,
        }
    }
    None
}

/// La flotte de la ferme. `None` si `vehicles.xml` est illisible. `mods` : (nom, titre, version) déclarés par la sauvegarde.
/// `cut` reçoit les listes coupées.
pub fn section(text: &str, farm: i64, mods: &[(String, String, String)], catalog: &mut Catalog, cut: &mut Cuts) -> Option<Value> {
    let doc = document(text).filter(|d| d.root_element().has_tag_name("vehicles"))?;
    let all: Vec<Node> = children(doc.root_element(), "vehicle").collect();
    let mut parents: HashMap<&str, &str> = HashMap::new();
    for v in &all {
        // recopié pour chaque outil attelé : un identifiant démesuré ne compte pas
        let Some(puller) = v.attribute("uniqueId").filter(|id| usable_id(id)) else { continue };
        parents.extend(attached(*v).take(MAX_ATTACHED).map(|tool| (tool, puller)));
    }
    let titles = mods.iter().filter(|(_, title, _)| !title.is_empty()).map(|(name, title, _)| (name.to_lowercase(), title.clone())).collect();
    let ads_format = mods.iter().any(|(name, _, version)| name == "FS25_AdvancedDamageSystem" && version.starts_with("0.9."));
    catalog.begin(mods.iter().map(|(name, ..)| name.as_str()));
    // les palettes et sacs sont aussi des « véhicules » pour le jeu
    let mine = all.iter().filter(|v| attr(**v, "farmId") == Some(farm as f64) && child(**v, "pallet").is_none());
    let mut list: Vec<Value> = Vec::new();
    for v in mine {
        if list.len() == MAX_VEHICLES {
            cut.insert(Cut::Vehicles);
            break;
        }
        if v.attribute("uniqueId").is_some_and(|id| !usable_id(id)) {
            cut.insert(Cut::Vehicles);
            continue;
        }
        list.extend(vehicle(*v, &titles, &parents, ads_format, catalog, cut));
    }
    catalog.end();
    Some(list.into())
}

#[cfg(test)]
#[path = "fleet_test.rs"]
pub mod tests;
